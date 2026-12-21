//! Campaign encounters and groups. The state of a running fight is separate.

#![allow(deprecated)]
#[cfg(test)]
use crate::content_workspace::patch_fields;
use crate::design::memo::Revised;
use crate::design::text_draft::{KeptCompare, TextDraft};
use crate::encounter_run::ad_hoc::RunCreatures;
use crate::encounter_settings::CombatFolder;
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{CampaignDocument, Catalogue, EntryRef},
    design::{self, Tone, colors, icons},
    library::note_path,
    party::Party,
    persistence::{Campaign, Module},
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    self, Entry,
    creature_filter::{Facets, Filter, Query},
    list_formats::Column,
    overrides::{Overrides, Resolved},
    row_count::{self, RowCount},
    sides::{self, Role, Sides},
};
use splat_content_ui::note_draft::NoteBody;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Arc, OnceLock},
};
use uuid::Uuid;

macro_rules! from_saved_sheets {
    () => {
        "from the sheets Splat saved last."
    };
}
pub const PARTY_SOURCE: &str = concat!("Party members come ", from_saved_sheets!());
const REPAIR_IN_ENTRIES: &str = "Repair this encounter in Library → Campaign only.";
const PARTY_FROM_CAMPAIGN: &str = concat!(
    "This encounter fills some rows from the campaign’s party. Edit those rows in Library → Campaign only. This editor adds party members ",
    from_saved_sheets!()
);

#[derive(Clone, PartialEq)]
struct Invalid {
    text: String,
    tone: Tone,
    missing: bool,
    rows: Option<RowCause>,
}

#[derive(Clone, Debug, PartialEq)]
enum RowCause {
    Deleted {
        names: Vec<String>,
        first_key: String,
    },
    Unreadable(Vec<String>, Vec<String>),
    Duplicate(String),
    PackageMissing {
        creature: String,
        package: String,
    },
    EncounterUnreadable(String),
    RosterUnreadable(String),
    Unnamed,
    LootHeading,
    SideUnnamed,
    HostileSideMissing,
    SideWithoutFoes,
    KeyShared(String),
    SideMissing(String),
    Unavailable(String),
    PartyFromCampaign,
    WithoutCreature(usize),
    StartingNotWhole {
        row: String,
        what: &'static str,
    },
    ChangedSideMissing {
        row: String,
        side: String,
    },
    HpAboveMax {
        row: String,
        hp: i64,
        max: i64,
    },
    ChangesInvalid(String),
}

impl Invalid {
    fn start_refusal(&self, encounter: &str) -> Option<design::results::Refusal> {
        use design::results::{Cause, FailedAct, Name, Recovery, Refusal, Rows, Step};
        let act = FailedAct::NotStarted {
            encounter: Name::new(encounter)?,
        };
        let row = |name: &str| Rows::new([Name::new(name)?]);
        let (cause, step) = match self.rows.as_ref()? {
            RowCause::Deleted { names, .. } => {
                let rows = Rows::new(names.iter().filter_map(|name| Name::new(name.as_str())))?;
                (
                    Cause::CreatureDeleted(rows.clone()),
                    Step::ReplaceRows(rows),
                )
            }
            RowCause::Unreadable(_, files) => {
                let creature = single_name(files)?;
                let name = Name::new(creature)?;
                (
                    Cause::CreatureUnreadable(name.clone()),
                    Step::FixInLibrary(name),
                )
            }
            RowCause::Duplicate(creature) => {
                let name = Name::new(creature.as_str())?;
                (
                    Cause::CreatureDuplicate(name.clone()),
                    Step::FixInLibrary(name),
                )
            }
            RowCause::PackageMissing { creature, package } => {
                let package = Name::new(package.as_str())?;
                (
                    Cause::PackageNotFound {
                        creature: Name::new(creature.as_str())?,
                        package: package.clone(),
                    },
                    Step::AddPackage(package),
                )
            }
            RowCause::EncounterUnreadable(file) => (
                Cause::EncounterUnreadable(Name::new(file.as_str())?),
                Step::RepairInEntries,
            ),
            RowCause::RosterUnreadable(file) => (
                Cause::RosterUnreadable(Name::new(file.as_str())?),
                Step::FixRosterRows,
            ),
            RowCause::Unnamed => (Cause::EncounterUnnamed, Step::EnterEncounterName),
            RowCause::LootHeading => (Cause::LootHeadingInNotes, Step::MoveLootLines),
            RowCause::SideUnnamed => (Cause::SideUnnamed, Step::RepairInEntries),
            RowCause::HostileSideMissing => (Cause::HostileSideMissing, Step::RepairInEntries),
            RowCause::SideWithoutFoes => (Cause::SideWithoutFoes, Step::RepairInEntries),
            RowCause::KeyShared(name) => (Cause::RowKeyShared(row(name)?), Step::RepairInEntries),
            RowCause::SideMissing(name) => {
                (Cause::RowSideMissing(row(name)?), Step::RepairInEntries)
            }
            RowCause::Unavailable(name) => (
                Cause::CreatureUnavailable(row(name)?),
                Step::ReplaceRows(row(name)?),
            ),
            RowCause::PartyFromCampaign => (Cause::PartyFromCampaign, Step::EditPartyRows),
            RowCause::WithoutCreature(index) => (
                Cause::RowWithoutCreature(Name::new(format!("Row {}", index + 1))?),
                Step::RepairInEntries,
            ),
            RowCause::StartingNotWhole { row: name, what } => (
                Cause::StartingNotWhole {
                    rows: row(name)?,
                    what: Name::new(*what)?,
                },
                Step::FixStartingValues(row(name)?),
            ),
            RowCause::ChangedSideMissing { row: name, side } => (
                Cause::ChangedSideMissing {
                    rows: row(name)?,
                    side: Name::new(side.as_str())?,
                },
                Step::FixChanges(row(name)?),
            ),
            RowCause::HpAboveMax { row: name, hp, max } => (
                Cause::StartingHpAboveMax {
                    rows: row(name)?,
                    hp: *hp,
                    max: *max,
                },
                Step::FixStartingValues(row(name)?),
            ),
            RowCause::ChangesInvalid(name) => (
                Cause::ChangesInvalid(row(name)?),
                Step::FixChanges(row(name)?),
            ),
        };
        Some(Refusal::new(act, cause, Recovery::First(step)))
    }

    fn because(mut self, cause: RowCause) -> Self {
        self.rows = Some(cause);
        self
    }

    fn missing(text: &str) -> Self {
        Self {
            missing: true,
            tone: Tone::Warning,
            ..Self::from(text)
        }
    }

    fn diagnosis(&self) -> design::save_row::Diagnosis<'static> {
        if self.missing {
            design::save_row::Diagnosis::incomplete(self.text.clone())
        } else if self.tone == Tone::Warning {
            design::save_row::Diagnosis::missing(self.text.clone())
        } else {
            design::save_row::Diagnosis::refused(self.text.clone())
        }
    }
}

impl std::fmt::Debug for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<String> for Invalid {
    fn from(text: String) -> Self {
        Self {
            text,
            tone: Tone::Error,
            missing: false,
            rows: None,
        }
    }
}

impl From<&str> for Invalid {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

fn named_note_path(
    root: &std::path::Path,
    folder: &str,
    name: &str,
    reserved: &BTreeSet<String>,
) -> Result<String, String> {
    let stem = note_stem(name)?;
    for number in 1..10000 {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" {number}")
        };
        let path = format!("{folder}/{stem}{suffix}.md");
        if !reserved.contains(&path) && !root.join(&path).exists() {
            return Ok(path);
        }
    }
    Err("Choose another name for this file.".into())
}

fn note_stem(name: &str) -> Result<String, String> {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*#[]^".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = stem.trim_matches([' ', '.']);
    if stem.is_empty() {
        return Err("Enter a file name.".into());
    }
    Ok(stem.to_owned())
}

#[path = "encounters/disk.rs"]
mod disk;
#[path = "encounters/forms.rs"]
pub mod forms;
#[path = "encounters/groups.rs"]
mod groups;
#[path = "encounters/history.rs"]
mod history;
#[path = "encounters/model.rs"]
pub mod model;
#[path = "encounters/reading.rs"]
mod reading;
#[path = "encounters/recovery.rs"]
mod recovery;
#[path = "encounters/results_key.rs"]
mod results_key;
#[path = "encounters/run_settings_view.rs"]
mod run_settings_view;
pub use run_settings_view::PartyNumber;
#[path = "encounters/runs.rs"]
mod runs;
#[path = "encounters/settings_drafts.rs"]
mod settings_drafts;
use crate::encounter_run::{RunDeletions, RunTarget};
use groups::GroupDraft;
pub(crate) use groups::{EDIT_GROUP, NO_MAX_HP_CAUSE, PACKAGES_LINK, member_fault};
pub use history::{Template, Templates};
#[cfg(any(test, feature = "test-support"))]
pub use runs::{ledger_rows_walked, rows_walked};
pub use splat_session_records::saved_runs::SavedRuns;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct RejectedNumbers(BTreeMap<String, String>);

impl RejectedNumbers {
    fn edit(&mut self, field: &str, input: &Result<i64, String>) -> Option<i64> {
        match input {
            Ok(value) => {
                self.0.remove(field);
                Some(*value)
            }
            Err(words) => {
                self.0.insert(field.to_owned(), words.clone());
                None
            }
        }
    }

    fn get(&self, field: &str) -> Option<&str> {
        self.0.get(field).map(String::as_str)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Slot {
    #[serde(skip)]
    rejected: RejectedNumbers,
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    creature: Option<EntryRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    party_slot: Option<String>,
    side: String,
    #[serde(default, skip_serializing_if = "RowCount::is_one")]
    count: RowCount,
    controller: Value,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    initial: Mapping,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    overrides: Mapping,
    #[serde(flatten)]
    extra: Mapping,
}

#[derive(Clone, Copy)]
enum AddAs<'a> {
    More(Option<&'a Catalogue>),
    Separate,
}

impl AddAs<'_> {
    fn combined_count(
        self,
        id: Uuid,
        reference: &EntryRef,
        count: u64,
        overrides: &Mapping,
        extra: &Mapping,
    ) -> Option<u64> {
        let Self::More(catalogue) = self else {
            return None;
        };
        if !overrides.is_empty()
            || !extra.is_empty()
            || !(1..content::encounter_group::MAX_COUNT).contains(&count)
        {
            return None;
        }
        (referenced_id(reference, catalogue) == Some(id)).then_some(count + 1)
    }
}

fn referenced_id(reference: &EntryRef, catalogue: Option<&Catalogue>) -> Option<Uuid> {
    reference
        .id
        .or_else(|| catalogue?.resolve_ref(reference).ok())
}

impl Slot {
    fn controller(party: bool) -> Value {
        let role = if party { "player" } else { "gm" };
        Mapping::from_iter([
            ("kind".into(), "manual".into()),
            ("role".into(), role.into()),
        ])
        .into()
    }

    fn add_one_more(&mut self, id: Uuid, how: AddAs<'_>) -> bool {
        if self.side == "enemies"
            && self.party_slot.is_none()
            && self.initial.is_empty()
            && self.rejected.is_empty()
            && let Some(reference) = self.creature.as_ref()
            && let Some(count) =
                how.combined_count(id, reference, self.count(), &self.overrides, &self.extra)
            && self.controller == Self::controller(false)
        {
            self.count = RowCount::new(count);
            true
        } else {
            false
        }
    }

    fn uses_side(&self, side: &str) -> bool {
        self.side.trim() == side || self.side_now().trim() == side
    }

    fn creature_id(&self, catalogue: Option<&Catalogue>) -> Option<Uuid> {
        referenced_id(self.creature.as_ref()?, catalogue)
    }

    fn definition<'a>(&self, catalogue: &'a Catalogue) -> Option<&'a Entry> {
        let id = catalogue.resolve_ref(self.creature.as_ref()?).ok()?;
        Some(&catalogue.entries.get(&id)?.entry)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Setup {
    roster: Vec<Slot>,
    sides: Mapping,
    assumptions: Value,
    completion: Value,
    limits: Value,
    #[serde(default = "sync_by_default", skip_serializing_if = "is_true")]
    combat_sync: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    repeatable: bool,
    #[serde(flatten)]
    extra: Mapping,
}
fn actor_key() -> String {
    format!("actor_{}", Uuid::new_v4().simple())
}

impl Setup {
    fn add_slot(&mut self, id: Uuid, party: bool, key: String) -> &mut Slot {
        for (key, value) in content::list_formats::default_sides() {
            self.sides.entry(key).or_insert(value);
        }
        self.roster.push_mut(Slot {
            rejected: Default::default(),
            key,
            creature: Some(EntryRef::id(id)),
            party_slot: None,
            side: if party { "party" } else { "enemies" }.into(),
            count: RowCount::ONE,
            controller: Slot::controller(party),
            initial: Mapping::new(),
            overrides: Mapping::new(),
            extra: Mapping::new(),
        })
    }
}
fn sync_by_default() -> bool {
    true
}
impl Slot {
    fn side_now(&self) -> &str {
        self.overrides
            .get("side")
            .and_then(Value::as_str)
            .unwrap_or(&self.side)
    }
    fn count(&self) -> u64 {
        self.count.brings(self.side_now())
    }
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_false(value: &bool) -> bool {
    !*value
}
#[cfg(test)]
fn yaml(text: &str) -> Value {
    serde_yaml_ng::from_str(text).expect("static YAML")
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            roster: Vec::new(),
            sides: content::list_formats::default_sides(),
            assumptions: Value::Sequence(Vec::new()),
            completion: Mapping::from_iter([("mode".into(), "manual".into())]).into(),
            limits: Mapping::from_iter([
                ("rounds".into(), 20.into()),
                ("resolution_events".into(), 10000.into()),
            ])
            .into(),
            combat_sync: sync_by_default(),
            repeatable: false,
            extra: Mapping::new(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct RosterFault {
    pub name: String,
    pub line: usize,
    pub problem: String,
    pub before: usize,
}

impl RosterFault {
    pub fn words(&self) -> String {
        row_fault_words(&self.name, self.line, &self.problem)
    }
}

#[derive(Clone)]
struct OwnedGroupsFound {
    found: design::save_row::Diagnosis<'static>,
    origin: Option<design::save_row::DraftOrigin>,
    footer: Option<EncounterFault>,
    cause: Option<String>,
}

fn owned_groups_found(
    groups: &[GroupDraft],
    snapshot: &Snapshot,
    encounter: Uuid,
) -> OwnedGroupsFound {
    use design::save_row::Diagnosis;
    let mut incomplete = None;
    let mut incomplete_cause = None;
    let mut chosen: Option<(Diagnosis<'static>, EncounterFault, String)> = None;
    for group in groups.iter().filter(|group| group.dirty()) {
        let Err(refusal) = group.check(snapshot, Some(encounter)) else {
            continue;
        };
        if refusal.diagnosis().only_incomplete() {
            let words = if group.is_empty() {
                empty_group_words(&group.name())
            } else {
                named_group_words(&group.name(), refusal.text())
            };
            incomplete_cause.get_or_insert(named_group_words(&group.name(), refusal.text()));
            incomplete.get_or_insert((words, group.origin()));
        } else {
            let words = named_group_words(&group.name(), refusal.text());
            let found = refusal.named(words.clone());
            let footer = match refusal.place() {
                groups::RefusalPlace::Footer | groups::RefusalPlace::SaveRow => words.clone(),
                groups::RefusalPlace::Member(..) => {
                    fix_group_row(refusal.row().unwrap_or("marked"), &group.name())
                }
                groups::RefusalPlace::BelongsTo => format!(
                    "Choose who {} belongs to before you save.",
                    group_words(&group.name())
                ),
            };
            if chosen
                .as_ref()
                .is_none_or(|(kept, ..)| found.outranks(kept))
            {
                let fault = EncounterFault::refusal(footer, &found);
                chosen = Some((found, fault, words));
            }
        }
    }
    let origin = incomplete.as_ref().map(|(_, origin)| *origin);
    let (refused, footer, cause) = match chosen {
        Some((found, footer, cause)) => (Some(found), Some(footer), Some(cause)),
        None => (
            None,
            incomplete.as_ref().map(|(words, _)| {
                EncounterFault::refusal(words.clone(), &Diagnosis::incomplete(words.as_str()))
            }),
            incomplete_cause,
        ),
    };
    let found = incomplete
        .map_or_else(Diagnosis::valid, |(words, _)| Diagnosis::incomplete(words))
        .and(refused.unwrap_or_else(Diagnosis::valid));
    OwnedGroupsFound {
        found,
        origin,
        footer,
        cause,
    }
}

fn owned_groups_key(snapshot: &Snapshot, draft: &Draft) -> (Uuid, Uuid, usize, u64) {
    (
        snapshot.revision,
        draft.id,
        draft.groups.len(),
        groups::revisions_issued(),
    )
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static OWNED_GROUP_WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

fn fix_group_row(row: &str, group: &str) -> String {
    format!(
        "Fix the {row} row of {} before you save.",
        group_words(group)
    )
}

fn group_words(name: &str) -> String {
    match name.trim() {
        "" => "the new group".to_owned(),
        name => name.to_owned(),
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FAIL_NEXT_WRITE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn named_group_words(name: &str, words: &str) -> String {
    match name.trim() {
        "" => words.to_owned(),
        name => format!("Group {name}: {words}"),
    }
}

fn empty_group_words(name: &str) -> String {
    match name.trim() {
        "" => "Add a creature to the new group first.".to_owned(),
        name => format!("Add a creature to {name} first."),
    }
}

fn unread_rows_found(reason: String) -> design::save_row::Diagnosis<'static> {
    design::save_row::Diagnosis::refused(reason)
}

pub(crate) fn unread_row_tone() -> Tone {
    unread_rows_found(String::new())
        .tone()
        .unwrap_or(Tone::Error)
}

struct RowFault<'a> {
    name: &'a str,
    line: usize,
    problem: &'a str,
}

impl design::outcome::Fault for RowFault<'_> {
    fn severity(&self) -> design::outcome::Severity {
        design::outcome::Severity::CannotRead
    }
    fn place(&self) -> Option<design::outcome::FaultPlace<'_>> {
        Some(design::outcome::FaultPlace {
            name: self.name.into(),
            line: u32::try_from(self.line).ok(),
        })
    }
    fn cause(&self) -> design::outcome::Sentence {
        outcome_words(&splat::content::layout::cause_words(self.problem))
    }
}

fn row_fault_words(name: &str, line: usize, problem: &str) -> String {
    design::outcome::fault_words(&RowFault {
        name,
        line,
        problem,
    })
    .as_str()
    .to_owned()
}

pub(crate) fn roster_faults(entry: &Entry, known: &BTreeMap<String, String>) -> Vec<RosterFault> {
    let Some(owned) = splat::content::list_formats::owned_table(&entry.body, false) else {
        return Vec::new();
    };
    let mut read = 0;
    let mut faults = Vec::new();
    for row in &owned.table.rows {
        let Some(first) = row.first() else {
            continue;
        };
        let line = first.line + entry.body_line.saturating_sub(1);
        let Some(flag) = entry.flags.iter().find(|flag| flag.line == line) else {
            read += 1;
            continue;
        };
        let label = owned.value(row, Column::Creature);
        let target = label
            .split("%%")
            .next()
            .unwrap_or(label)
            .trim()
            .trim_start_matches("[[")
            .trim_end_matches("]]");
        let named = owned.value(row, Column::Name);
        let name = if !named.is_empty() {
            named.to_owned()
        } else if target.is_empty() {
            format!("Row on line {line}")
        } else {
            known
                .get(target)
                .cloned()
                .unwrap_or_else(|| target.rsplit('|').next().unwrap_or(target).to_owned())
        };
        let Some(problem) = flag.words() else {
            continue;
        };
        faults.push(RosterFault {
            name,
            line,
            problem,
            before: read,
        });
    }
    faults
}

fn fix_roster_rows(count: usize) -> &'static str {
    if count == 1 {
        "Fix this roster row or remove it in Obsidian before starting the fight."
    } else {
        "Fix these roster rows or remove them in Obsidian before starting the fight."
    }
}

fn unread_notes(
    path: &str,
    flags: &[splat::content::layout::Flag],
    faults: &[RosterFault],
) -> Vec<(String, Tone)> {
    flags
        .iter()
        .map(|flag| {
            let row = faults.iter().find(|fault| fault.line == flag.line);
            let tone = if row.is_some() {
                unread_row_tone()
            } else {
                Tone::Warning
            };
            (unread_note(path, flag, row, faults), tone)
        })
        .collect()
}

fn unread_note(
    path: &str,
    flag: &splat::content::layout::Flag,
    row: Option<&RosterFault>,
    faults: &[RosterFault],
) -> String {
    let Some(words) = flag.words() else {
        return match row {
            _ if faults.is_empty() => format!("{path}: {}", flag.message),
            Some(fault) => format!("{}: {}", fault.name, flag.message),
            None => flag.message.clone(),
        };
    };
    match row {
        _ if faults.is_empty() => format!("{path}, line {}: {words}", flag.line),
        Some(fault) => row_fault_words(&fault.name, flag.line, &words),
        None => flag.message.clone(),
    }
}

pub use splat_content_ui::content_actions::content_issue_count;

struct UnreadRows {
    notes: Vec<(String, Tone)>,
    faults: usize,
    path: String,
}

struct UnreadFault {
    fault: EncounterFault,
    file: Option<String>,
}

fn unread_message<A>(
    fault: &dyn design::outcome::Fault,
    file: Option<(&std::path::Path, &str)>,
) -> design::outcome::FaultMessage<A> {
    let message = design::outcome::FaultMessage::new(fault);
    match file {
        Some((root, path)) => {
            message.file(design::outcome::FileLine::new(root, path).edit().show())
        }
        None => message,
    }
}

pub fn unread_row_message(
    row: &RosterFault,
    file: Option<&(std::path::PathBuf, String)>,
) -> design::outcome::plain::PlainLine<design::outcome::NoPress> {
    let fault = RowFault {
        name: &row.name,
        line: row.line,
        problem: &row.problem,
    };
    let source = file.map(|(root, path)| (root.as_path(), path.as_str()));
    unread_message(&fault, source).into_plain()
}

impl UnreadRows {
    fn faults(self) -> Vec<UnreadFault> {
        let Self {
            mut notes,
            faults,
            path,
        } = self;
        let Some((last, last_tone)) = notes.pop() else {
            return Vec::new();
        };
        let mut found: Vec<UnreadFault> = notes
            .into_iter()
            .map(|(note, tone)| UnreadFault {
                fault: EncounterFault::FileFlag(note, tone),
                file: None,
            })
            .collect();
        found.push(if faults == 0 {
            UnreadFault {
                fault: EncounterFault::FileFlag(last, last_tone),
                file: None,
            }
        } else {
            UnreadFault {
                fault: EncounterFault::FileFlag(
                    format!("{last} {}", fix_roster_rows(faults)),
                    unread_row_tone(),
                ),
                file: Some(path),
            }
        });
        found
    }
}

fn roster_fault_reason(path: &str, faults: &[RosterFault]) -> Option<String> {
    (!faults.is_empty()).then(|| {
        format!(
            "{}: {}. {}",
            path,
            faults
                .iter()
                .map(|fault| {
                    row_fault_words(&fault.name, fault.line, &fault.problem)
                        .trim_end_matches('.')
                        .to_owned()
                })
                .collect::<Vec<_>>()
                .join("; "),
            fix_roster_rows(faults.len())
        )
    })
}

#[derive(Serialize, Deserialize)]
struct Draft {
    #[serde(skip)]
    recovery: disk::Recovery,
    id: Uuid,
    path: String,
    #[serde(with = "recovery::Origin")]
    origin: design::save_row::DraftOrigin,
    baseline: Option<String>,
    source: String,
    name: String,
    setup: Setup,
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::note"
    )]
    body: NoteBody,
    saved_name: String,
    saved_setup: Setup,
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::saved"
    )]
    saved_body: Revised<String>,
    #[serde(skip)]
    same_body: KeptCompare,
    loot: Vec<String>,
    saved_loot: Vec<String>,
    loot_owned: bool,
    loot_before: Option<String>,
    #[serde(skip)]
    flags: Vec<splat::content::layout::Flag>,
    groups: Vec<GroupDraft>,
    deleted_groups: Vec<GroupDraft>,
    #[serde(skip)]
    pending_move: Option<String>,
    groups_read: bool,
    #[serde(skip)]
    group_faults: Vec<EncounterFault>,
    add_to: Option<String>,
    #[serde(skip)]
    focus_group: Option<String>,
    #[serde(skip)]
    reveal_added: Option<String>,
    #[serde(skip)]
    groups_written: bool,
    #[serde(skip)]
    new_results: Vec<DraftUndo>,
    #[serde(skip)]
    added_sides: Mapping,
    #[serde(skip)]
    drop_refusal: Option<model::RefusedDrop>,
    #[serde(skip)]
    results_ended: bool,
    results_key: results_key::ResultsKey,
}
impl Draft {
    fn new() -> Self {
        let id = Uuid::new_v4();
        let name = "New encounter".to_owned();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter\nsplat_name: New encounter\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n"
        );
        Self::from_source(id, source, name, Setup::default(), String::new())
    }

    fn open(root: &std::path::Path, path: &str) -> Result<Self, String> {
        let text = fs::read_to_string(note_path(root, path)?)
            .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
        let entry = Entry::parse(path, &text)?;
        if entry.kind != "encounter" {
            return Err("Select an encounter note.".into());
        }
        let setup: Setup = serde_yaml_ng::from_value(entry.fields["splat_encounter"].clone())
            .map_err(|e| format!("This encounter needs repair in Library → Campaign only: {e}"))?;
        let prose = splat::content::list_formats::prose(&entry);
        Ok(Self {
            path: path.into(),
            origin: design::save_row::DraftOrigin::Saved,
            baseline: Some(text.clone()),
            flags: entry.flags.clone(),
            groups_read: false,
            ..Self::from_source(entry.id, text, entry.name.clone(), setup, prose)
        })
    }

    fn from_source(id: Uuid, source: String, name: String, setup: Setup, prose: String) -> Self {
        let loot_before = splat::content::loot::heading_after(&prose);
        let list::Notes {
            body,
            loot,
            loot_owned,
        } = list::notes_and_loot(prose);
        Self {
            recovery: Default::default(),
            id,
            path: format!("{id}.md"),
            origin: design::save_row::DraftOrigin::New,
            baseline: None,
            source,
            saved_name: name.clone(),
            name,
            saved_setup: setup.clone(),
            setup,
            saved_body: Revised::new(body.clone()),
            same_body: KeptCompare::default(),
            body: NoteBody::new(&body),
            saved_loot: loot.clone(),
            loot,
            loot_owned,
            loot_before,
            flags: Vec::new(),
            groups: Vec::new(),
            deleted_groups: Vec::new(),
            pending_move: None,
            groups_read: true,
            group_faults: Vec::new(),
            add_to: None,
            focus_group: None,
            reveal_added: None,
            groups_written: false,
            new_results: Vec::new(),
            added_sides: Mapping::new(),
            drop_refusal: None,
            results_ended: false,
            results_key: results_key::ResultsKey::new(),
        }
    }
    fn body_saved(&self) -> bool {
        self.body.same_as(
            self.saved_body.revision(),
            &self.saved_body,
            &self.same_body,
        )
    }

    fn dirty(&self) -> bool {
        self.baseline.is_none()
            || self.name != self.saved_name
            || self.setup != self.saved_setup
            || !self.body_saved()
            || self.loot != self.saved_loot
            || self.groups.iter().any(GroupDraft::dirty)
            || !self.deleted_groups.is_empty()
    }
    fn take_new_results(&mut self) -> Vec<DraftUndo> {
        std::mem::take(&mut self.new_results)
    }
    fn undo_result(&mut self, undo: &DraftUndo) {
        match undo {
            DraftUndo::Increased { row, .. } => {
                if let Some(index) = self.slot_index(&row.key) {
                    self.setup.roster[index].count = RowCount::new(row.count() - 1);
                }
            }
            DraftUndo::Added { rows, .. } => {
                let keys: std::collections::HashSet<_> = rows.iter().map(|row| &row.key).collect();
                self.setup.roster.retain(|slot| !keys.contains(&slot.key));
                self.added_sides.retain(|key, value| {
                    if self.setup.sides.get(key) != Some(value) {
                        return false;
                    }
                    let uses = |row: &Slot| key.as_str().is_some_and(|side| row.uses_side(side));
                    if self.setup.roster.iter().any(uses)
                        || (!rows.iter().any(uses) && key.as_str().is_some_and(sides::custom))
                    {
                        return true;
                    }
                    self.setup.sides.remove(key);
                    false
                });
            }
            DraftUndo::Replacement { before, .. } => {
                for row in before {
                    if let Some(at) = self.slot_index(&row.key) {
                        self.setup.roster[at].clone_from(row);
                    }
                }
            }
            DraftUndo::MovedRow { row, place, .. } => {
                if let Some(at) = self.slot_index(&row.key) {
                    let slot = self.setup.roster.remove(at);
                    place.restore(&mut self.setup.roster, slot, |s| &s.key);
                }
            }
            DraftUndo::RemovedRow {
                place, slot, sides, ..
            } => {
                for (key, value) in sides {
                    self.setup
                        .sides
                        .entry(key.clone())
                        .or_insert_with(|| value.clone());
                }
                place.restore(&mut self.setup.roster, (**slot).clone(), |s| &s.key);
            }
            DraftUndo::CopiedGroup { key, .. } => {
                if let Some(at) = self.groups.iter().position(|g| g.results_key() == *key) {
                    let group = self.groups.remove(at);
                    self.add_to.take_if(|path| path.as_str() == group.path());
                    self.focus_group
                        .take_if(|path| path.as_str() == group.path());
                }
            }
            DraftUndo::RemovedGroup { index, group } => self.undo_removed_group(*index, group),
            DraftUndo::MovedGroup { key, from, .. } => {
                if let Some(group) = self
                    .groups
                    .iter_mut()
                    .find(|group| group.results_key() == *key)
                {
                    group.set_owner(from.clone());
                }
            }
        }
    }
    fn undo_removed_group(&mut self, index: usize, removed: &GroupDraft) {
        let back = self
            .deleted_groups
            .iter()
            .position(|group| group.results_key() == removed.results_key())
            .map_or_else(|| removed.clone(), |at| self.deleted_groups.remove(at));
        let at = index.min(self.groups.len());
        self.groups.insert(at, back);
    }
    fn empty_group_reason(&self) -> Option<String> {
        self.groups
            .iter()
            .find(|group| group.is_empty() && group.dirty())
            .map(|group| empty_group_words(&group.name()))
    }
    fn read_groups(&mut self, root: &std::path::Path, snapshot: &Snapshot) {
        self.groups_read = true;
        for group in snapshot.groups.for_encounter(self.id) {
            match GroupDraft::open(root, &group.path, Some(snapshot)) {
                Ok(draft) if draft.id() == group.id && draft.belongs_to(self.id) => {
                    self.groups.push(draft);
                }
                Ok(_) => self.group_faults.push(EncounterFault::FileWarning(format!(
                    "{} changed since the list was read. Reload the list to see its group.",
                    group.path
                ))),
                Err(error) => self
                    .group_faults
                    .push(EncounterFault::FileFlag(error, Tone::Error)),
            }
        }
    }
    fn adds_to_group(&self) -> bool {
        let Some(path) = self.add_to.as_deref() else {
            return false;
        };
        self.groups.iter().any(|group| group.path() == path)
    }
    fn target_group(&mut self) -> Option<&mut GroupDraft> {
        let path = self.add_to.as_deref()?;
        self.groups.iter_mut().find(|group| group.path() == path)
    }
    fn add_chosen(&mut self, id: Uuid, party: bool) {
        match self.target_group() {
            Some(group) => {
                group.add(id);
            }
            None => {
                self.reveal_added = Some(self.add(id, party).key.clone());
            }
        }
    }

    fn add_participant(
        &mut self,
        id: Uuid,
        name: &str,
        party: bool,
        npc_stat: Option<Uuid>,
        how: AddAs<'_>,
    ) {
        self.drop_refusal = None;
        if let Some(group) = self.target_group() {
            group.add_result(id, name, npc_stat, how);
        } else if !party
            && npc_stat.is_none()
            && let Some(last) = self.setup.roster.last_mut()
            && last.add_one_more(id, how)
        {
            self.reveal_added = Some(last.key.clone());
            self.new_results.push(DraftUndo::Increased {
                name: name.to_owned(),
                row: Box::new(last.clone()),
            });
        } else {
            self.add_rows(Addition::Named(name.to_owned()), |draft| {
                let slot = draft.add(npc_stat.unwrap_or(id), party);
                if npc_stat.is_some() {
                    slot.overrides.insert("name".into(), name.into());
                }
                draft.keep_sides();
            });
        }
    }

    fn add_rows(&mut self, name: Addition, add: impl FnOnce(&mut Self)) {
        let first = self.setup.roster.len();
        let before = self.setup.sides.clone();
        add(self);
        let rows = &self.setup.roster[first..];
        if !rows.is_empty() {
            self.drop_refusal = None;
            for (key, value) in &self.setup.sides {
                if !before.contains_key(key) {
                    self.added_sides.insert(key.clone(), value.clone());
                }
            }
            self.reveal_added = rows.last().map(|slot| slot.key.clone());
            self.new_results.push(DraftUndo::Added {
                name,
                rows: rows.to_vec(),
            });
        }
    }
    fn text(&self) -> Result<String, String> {
        let prose = (!self.body_saved() || self.loot != self.saved_loot).then(|| self.prose());
        self.recovery.draft_text(
            &self.source,
            prose.as_deref(),
            &self.name,
            "splat_encounter",
            &self.setup,
        )
    }
    fn prose(&self) -> String {
        if self.loot_owned {
            splat::content::loot::with(&self.body, &self.loot, self.loot_before.as_deref())
        } else {
            self.body.as_str().to_owned()
        }
    }
    fn write_text(&self, snapshot: &Snapshot) -> Result<String, String> {
        disk::write_text(self.text()?, snapshot)
    }

    fn add(&mut self, id: Uuid, party: bool) -> &mut Slot {
        self.setup.add_slot(id, party, actor_key())
    }
    #[cfg(test)]
    fn save(
        &mut self,
        campaign: &Campaign,
        modules: &[Module],
    ) -> Result<crate::file_batch::FileAct, ActFault> {
        self.save_with(campaign, modules, None)
    }

    fn save_with(
        &mut self,
        campaign: &Campaign,
        modules: &[Module],
        current: Option<&Snapshot>,
    ) -> Result<crate::file_batch::FileAct, ActFault> {
        if let Some(reason) = &self.pending_move {
            return Err(reason.clone().into());
        }
        let snapshot = self.check_now(campaign, modules, current)?;
        let files = disk::Files::for_save(&campaign.path, &snapshot)?;
        self.recovery.check(
            &files,
            &mut self.path,
            self.baseline.as_deref(),
            ("encounter", &self.name),
        )?;
        if self.baseline.is_none() {
            let folder = CombatFolder::Encounters
                .note_directory(campaign, snapshot.saved_options.encounter_folder.as_str())?;
            self.path = named_note_path(&campaign.path, &folder, &self.name, &BTreeSet::new())?;
        }
        let text = self.write_text(&snapshot)?;
        let entry = Entry::parse(&self.path, &text)?;
        debug_assert_eq!(entry.id, self.id);
        let mut group_texts = Vec::new();
        let mut reserved_paths = BTreeSet::from([self.path.clone()]);
        for (index, group) in self.groups.iter_mut().enumerate() {
            if group.dirty() {
                let old_path = group.path().to_owned();
                let checked = group.prepare_path(campaign, &snapshot, &files, &reserved_paths);
                if self.add_to.as_deref() == Some(old_path.as_str()) {
                    self.add_to = Some(group.path().to_owned());
                }
                if self.focus_group.as_deref() == Some(old_path.as_str()) {
                    self.focus_group = Some(group.path().to_owned());
                }
                checked?;
                reserved_paths.insert(group.path().to_owned());
                let text = group
                    .checked(&snapshot, campaign, Some(self.id))
                    .map_err(|e| match group.name().trim() {
                        "" => e,
                        name => format!("Group {name}: {e}"),
                    })?;
                group_texts.push((index, text));
            }
        }
        for group in &self.deleted_groups {
            group.check_delete(campaign, &files)?;
        }
        let mut names = BTreeSet::from([content::links::fold(self.name.trim())]);
        for name in self.groups.iter().filter_map(GroupDraft::linkable_name) {
            if !names.insert(content::links::fold(name)) {
                return Err(format!(
                    "Group {name}: a group for any encounter needs a name of its own. Choose another name."
                )
                .into());
            }
        }
        CampaignDocument::load(campaign)?;
        let mut changes = Vec::new();
        let path = note_path(&campaign.path, &self.path)?;
        let folder = path.parent().ok_or("Missing encounter folder")?;
        fs::create_dir_all(folder).map_err(splat_content::file_fault::on_make_folder(folder))?;
        if self.baseline.as_deref() != Some(text.as_str()) {
            changes.push(crate::file_batch::Change::text(
                path,
                self.baseline.as_deref(),
                Some(&text),
            ));
        }
        for (index, text) in &group_texts {
            changes.push(self.groups[*index].change(campaign, Some(text))?);
        }
        for group in &self.deleted_groups {
            if group.has_file() {
                changes.push(group.change(campaign, None)?);
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(error) = FAIL_NEXT_WRITE.with(std::cell::RefCell::take) {
            return Err(error.into());
        }
        let act = crate::file_batch::FileAct::write(changes)?;
        self.saved_text(text);
        for (index, text) in group_texts {
            let group = &mut self.groups[index];
            group.saved_text(&text);
            self.groups_written = true;
        }
        for _ in &self.deleted_groups {
            self.groups_written = true;
        }
        self.deleted_groups.clear();
        let id = self.id;
        self.groups.retain(|group| group.belongs_to(id));
        if !self.adds_to_group() {
            self.add_to = None;
        }
        self.drop_refusal = None;
        self.added_sides.clear();
        self.new_results.clear();
        self.results_ended = true;
        Ok(act)
    }
    fn saved_text(&mut self, text: String) {
        self.source = text.clone();
        self.baseline = Some(text);
        self.origin = design::save_row::DraftOrigin::Saved;
        self.saved_name = self.name.clone();
        self.saved_setup = self.setup.clone();
        self.saved_body = Revised::new(self.body.as_str().to_owned());
        self.saved_loot = self.loot.clone();
        self.recovery = Default::default();
    }
    fn check_now<'a>(
        &self,
        campaign: &Campaign,
        modules: &[Module],
        current: Option<&'a Snapshot>,
    ) -> Result<CheckedRoster<'a>, ActFault> {
        let basis = reading::Basis::begin(reading::Inputs { campaign, modules });
        let document = CampaignDocument::load_with_modules(campaign, modules)?;
        let catalogue = Catalogue::load(modules, Some(campaign))?;
        self.check_roster(campaign, current, basis, document, catalogue)
    }

    fn check_roster<'a>(
        &self,
        campaign: &Campaign,
        current: Option<&'a Snapshot>,
        basis: reading::Basis,
        document: CampaignDocument,
        catalogue: Arc<Catalogue>,
    ) -> Result<CheckedRoster<'a>, ActFault> {
        if let Some(snapshot) = current
            && snapshot.catalogue.revision() == catalogue.revision()
            && snapshot.campaign_text == document.text
            && self.validate(snapshot).is_ok()
        {
            return Ok(CheckedRoster::Current(snapshot));
        }
        let snapshot = Snapshot::from_catalogue(campaign, document, catalogue)?;
        match self.validate(&snapshot) {
            Ok(()) => Ok(CheckedRoster::Fresh(Box::new(snapshot))),
            Err(refusal) => Err(ActFault::Refused {
                refusal,
                read: Box::new(FreshRead { snapshot, basis }),
            }),
        }
    }

    fn validate(&self, snapshot: &Snapshot) -> Result<(), Invalid> {
        #[cfg(any(test, feature = "test-support"))]
        VALIDATIONS.with(|count| count.set(count.get() + 1));
        let file = self
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&self.path)
            .to_owned();
        let entry = Entry::parse(&self.path, &self.source).map_err(|error| {
            Invalid::from(error).because(RowCause::EncounterUnreadable(file.clone()))
        })?;
        if let Some(reason) = roster_fault_reason(
            &self.path,
            &roster_faults(&entry, &snapshot.known_creature_names),
        ) {
            return Err(Invalid {
                tone: unread_row_tone(),
                ..Invalid::from(reason).because(RowCause::RosterUnreadable(file))
            });
        }
        if self.name.trim().is_empty() {
            return Err(Invalid::missing("Enter an encounter name.").because(RowCause::Unnamed));
        }
        if self.loot_owned && splat::content::loot::has_section(&self.body) {
            return Err(Invalid::from("Read-aloud and notes has a Loot heading. Put those lines in the Loot list, or rename the heading.").because(RowCause::LootHeading));
        }
        let mut keys = BTreeSet::new();
        let mut characters = BTreeSet::new();
        for (side, data) in &self.setup.sides {
            if side.as_str().is_none_or(|s| s.trim().is_empty()) {
                return Err(Invalid::from("Sides need names.").because(RowCause::SideUnnamed));
            }
            let hostile = data
                .get("hostile_to")
                .and_then(Value::as_sequence)
                .ok_or_else(|| {
                    Invalid::from("Each side needs a list of the sides it fights.")
                        .because(RowCause::SideWithoutFoes)
                })?;
            if hostile.iter().any(|s| !self.setup.sides.contains_key(s)) {
                return Err(Invalid::from("A hostile side is missing.")
                    .because(RowCause::HostileSideMissing));
            }
        }
        for (index, slot) in self.setup.roster.iter().enumerate() {
            let row = || roster_row(index, slot, snapshot);
            let shown = || shown_row_name(slot, snapshot);
            if let Some((_, label)) = [
                ("count", "Count"),
                ("hp", "Starting HP"),
                ("temporary_hp", "Temp HP"),
            ]
            .into_iter()
            .find(|(field, _)| slot.rejected.get(field).is_some())
            {
                return Err(
                    Invalid::from(format!("{}: correct {label} before saving.", row()))
                        .because(RowCause::ChangesInvalid(shown())),
                );
            }
            if slot.key.trim().is_empty() || !keys.insert(&slot.key) {
                return Err(Invalid::from(format!(
                    "{} shares its identity with another row, or has none. {REPAIR_IN_ENTRIES}",
                    row()
                ))
                .because(RowCause::KeyShared(shown())));
            }
            if !self
                .setup
                .sides
                .contains_key(Value::from(slot.side.clone()))
            {
                return Err(Invalid::from(format!(
                    "{}: its side is not in this encounter.",
                    row()
                ))
                .because(RowCause::SideMissing(shown())));
            }
            match (&slot.creature, &slot.party_slot) {
                (Some(reference), None) => {
                    let id = snapshot
                        .catalogue
                        .resolve_ref(reference)
                        .map_err(|_| self.missing_creature(snapshot, slot, reference))?;
                    let Some(creature) = snapshot.creature_by_id(id) else {
                        return Err(Invalid::from(format!(
                            "{}: this creature is unavailable in campaign content.",
                            row()
                        ))
                        .because(RowCause::Unavailable(shown())));
                    };
                    if creature.repeated_character(slot, &mut characters) {
                        return Err(Invalid::from(format!(
                            "{} uses the same character more than once. Remove the extra row or reduce its count.",
                            row()
                        )));
                    }
                    self.validate_overrides(
                        (&row(), &shown()),
                        slot,
                        &snapshot.catalogue.entries[&id].entry,
                    )?;
                }
                (None, Some(_)) => {
                    return Err(
                        Invalid::from(PARTY_FROM_CAMPAIGN).because(RowCause::PartyFromCampaign)
                    );
                }
                _ => {
                    return Err(Invalid::from(format!(
                        "{} needs one creature or one party member.",
                        row()
                    ))
                    .because(RowCause::WithoutCreature(index)));
                }
            }
            for (field, words) in [("hp", "HP"), ("temporary_hp", "Temporary HP")] {
                if slot
                    .initial
                    .get(field)
                    .is_some_and(|v| v.as_u64().is_none())
                {
                    return Err(Invalid::from(format!(
                        "{}: its starting {words} must be a whole number, 0 or more.",
                        row()
                    ))
                    .because(RowCause::StartingNotWhole {
                        row: shown(),
                        what: words,
                    }));
                }
            }
        }
        Ok(())
    }
    fn missing_creature(&self, snapshot: &Snapshot, slot: &Slot, reference: &EntryRef) -> Invalid {
        let catalogue = &snapshot.catalogue;
        let unreadable = catalogue.unreadable_ref(reference);
        let base_name = |slot: &Slot| roster_base_name(slot, None, &snapshot.known_creature_names);
        let mut rows = Vec::new();
        let mut files = Vec::new();
        for affected in &self.setup.roster {
            if let Some(creature) = &affected.creature
                && catalogue.resolve_ref(creature).is_err()
                && catalogue.unreadable_ref(creature).is_some() == unreadable.is_some()
            {
                rows.push(roster_name(affected, None, &snapshot.known_creature_names));
                if unreadable.is_some_and(|note| !note.duplicate) {
                    files.push(base_name(affected));
                }
            }
        }
        let (text, cause) = if let Some(note) = unreadable {
            let text = fix_unreadable_rows(&rows);
            let cause = if note.duplicate {
                RowCause::Duplicate(base_name(slot))
            } else {
                RowCause::Unreadable(rows, files)
            };
            (text, cause)
        } else {
            let text = replace_deleted_rows(&rows);
            let cause = match catalogue.missing_package_of(reference) {
                Some(package) => RowCause::PackageMissing {
                    creature: base_name(slot),
                    package,
                },
                None => RowCause::Deleted {
                    names: rows,
                    first_key: slot.key.clone(),
                },
            };
            (text, cause)
        };
        Invalid {
            missing: false,
            rows: Some(cause),
            tone: missing_creature_tone(unreadable),
            text,
        }
    }

    fn validate_overrides(
        &self,
        (row, shown): (&str, &str),
        slot: &Slot,
        entry: &Entry,
    ) -> Result<(), Invalid> {
        let named = |error: String| {
            Invalid::from(format!("{row}: {error}"))
                .because(RowCause::ChangesInvalid(shown.to_owned()))
        };
        let overrides = groups::view::checked_changes(&slot.overrides).map_err(named)?;
        let resolved = overrides.resolve_for(entry, &slot.side).map_err(named)?;
        if let Some(side) = &overrides.side
            && !self.setup.sides.contains_key(side.trim())
        {
            return Err(Invalid::from(format!(
                "{row}: side {side} is not a side of this encounter."
            ))
            .because(RowCause::ChangedSideMissing {
                row: shown.to_owned(),
                side: side.trim().to_owned(),
            }));
        }
        if overrides.max_hp.is_some()
            && let (Some(hp), Some(max)) = (
                slot.initial.get("hp").and_then(Value::as_i64),
                resolved.max_hp,
            )
            && hp > max
        {
            return Err(Invalid::from(format!(
                "{row}: starting HP {hp} is above the changed maximum of {max}."
            ))
            .because(RowCause::HpAboveMax {
                row: shown.to_owned(),
                hp,
                max,
            }));
        }
        Ok(())
    }
}
fn with_body(text: &str, body: &str) -> String {
    let front = text.strip_prefix('\u{feff}').unwrap_or(text);
    let skipped = text.len() - front.len();
    let end = front.strip_prefix("---").and_then(|rest| {
        rest.match_indices("\n---")
            .find(|(at, _)| {
                rest[at + 4..]
                    .chars()
                    .next()
                    .is_none_or(|c| c == '\n' || c == '\r')
            })
            .map(|(at, _)| skipped + 3 + at + 4)
    });
    let Some(end) = end else {
        return text.to_owned();
    };
    format!("{}\n\n{}\n", &text[..end], body.trim_end())
}

enum CreatureStep {
    Close,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct CreatureFields {
    name: String,
    hp: String,
    armor_class: String,
    initiative: String,
    cr: String,
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::document"
    )]
    body: TextDraft,
}

#[derive(Serialize, Deserialize)]
struct CreatureEditor {
    #[serde(skip)]
    recovery: disk::Recovery,
    #[serde(with = "recovery::Origin")]
    origin: design::save_row::DraftOrigin,
    path: String,
    baseline: String,
    fields: CreatureFields,
    saved: CreatureFields,
    #[serde(skip)]
    same_body: KeptCompare,
    #[serde(skip)]
    error: Option<String>,
    #[serde(skip)]
    focus: Option<forms::CreatureField>,
    copy: Option<CreatureCopy>,
}

#[derive(Serialize, Deserialize)]
struct CreatureCopy {
    plan: crate::content_workspace::CopyPlan,
    encounter: Uuid,
    target: CopyTarget<String>,
    was: EntryRef,
    id: Uuid,
    from: String,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub enum CopyTarget<Row> {
    Row(Row),
    NewRow,
    Choose,
}

impl CreatureCopy {
    fn belongs_to(&self, draft: &Draft) -> bool {
        self.encounter == draft.id
    }

    fn destination(&self, draft: &Draft) -> CopyTarget<usize> {
        if !self.belongs_to(draft) {
            return CopyTarget::Choose;
        }
        match &self.target {
            CopyTarget::Row(key) => draft
                .slot_index(key)
                .filter(|&index| draft.setup.roster[index].creature.as_ref() == Some(&self.was))
                .map_or(CopyTarget::Choose, CopyTarget::Row),
            CopyTarget::NewRow => CopyTarget::NewRow,
            CopyTarget::Choose => CopyTarget::Choose,
        }
    }
}

const MADE_UP_FOLDER: &str = "Creatures";

fn creature_hp(text: &str) -> Result<i64, String> {
    crate::encounter_run::ad_hoc::hit_points(text)?.ok_or_else(|| "Enter the hit points.".into())
}

fn creature_ac(text: &str) -> Result<i64, String> {
    crate::encounter_run::ad_hoc::armor_class(text)?.ok_or_else(|| "Enter the armor class.".into())
}

impl CreatureEditor {
    fn made_up() -> Self {
        let id = Uuid::new_v4();
        let fields = CreatureFields::default();
        Self {
            recovery: Default::default(),
            origin: design::save_row::DraftOrigin::New,
            path: String::new(),
            baseline: format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: creature\nsplat_name: New creature\n---\n"
            ),
            saved: fields.clone(),
            fields,
            same_body: KeptCompare::default(),
            error: None,
            focus: Some(forms::CreatureField::Name),
            copy: None,
        }
    }

    fn shown_name(&self) -> String {
        match self.fields.name.trim() {
            "" => "New creature".to_owned(),
            name => name.to_owned(),
        }
    }

    fn made_up_id(&self) -> Option<Uuid> {
        if self.origin != design::save_row::DraftOrigin::New || self.copy.is_some() {
            return None;
        }
        Entry::parse("new.md", &self.baseline)
            .ok()
            .map(|entry| entry.id)
    }

    fn open(
        root: &std::path::Path,
        path: &str,
        focus: forms::CreatureField,
    ) -> Result<Self, String> {
        let text = fs::read_to_string(note_path(root, path)?)
            .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
        Self::of_text(path, text, focus)
    }

    fn copy_of(copy: CreatureCopy, focus: forms::CreatureField) -> Result<Self, String> {
        let mut editor = Self::of_text(&copy.plan.relative, copy.plan.text.clone(), focus)?;
        editor.origin = design::save_row::DraftOrigin::New;
        editor.copy = Some(copy);
        Ok(editor)
    }

    fn of_text(path: &str, text: String, focus: forms::CreatureField) -> Result<Self, String> {
        let entry = Entry::parse(path, &text)?;
        let stat = |name: &str| entry.stat(name).map_or_else(String::new, |n| n.to_string());
        let initiative = entry
            .stat("initiative")
            .map_or_else(String::new, |bonus| format!("{bonus:+}"));
        let fields = CreatureFields {
            hp: stat("max_hp"),
            armor_class: stat("armor_class"),
            initiative,
            cr: crate::library::presentation::challenge_text(&entry)
                .and_then(|text| text.split_whitespace().next())
                .unwrap_or_default()
                .to_owned(),
            body: TextDraft::new(entry.body.trim()),
            name: entry.name.clone(),
        };
        Ok(Self {
            recovery: Default::default(),
            origin: design::save_row::DraftOrigin::Saved,
            path: path.to_owned(),
            baseline: text,
            saved: fields.clone(),
            fields,
            same_body: KeptCompare::default(),
            error: None,
            focus: Some(focus),
            copy: None,
        })
    }
    fn dirty(&self) -> bool {
        let (saved, now) = (&self.saved, &self.fields);
        self.copy.is_some()
            || saved.name != now.name
            || saved.hp != now.hp
            || saved.armor_class != now.armor_class
            || saved.initiative != now.initiative
            || saved.cr != now.cr
            || !self.body_saved()
    }

    fn body_saved(&self) -> bool {
        let saved = &self.saved.body;
        self.fields
            .body
            .same_as(saved.revision(), saved, &self.same_body)
    }
    fn text(&self) -> Result<String, String> {
        let CreatureFields {
            name,
            hp,
            armor_class,
            initiative,
            cr,
            body,
        } = &self.fields;
        if name.trim().is_empty() {
            return Err("Enter a name.".into());
        }
        let whole = self.origin == design::save_row::DraftOrigin::New && self.copy.is_none();
        let changed = |now: &String, was: &String| whole || now != was;
        let initiative_of = |typed: &str| -> Result<i64, String> {
            Ok(match typed.trim() {
                "" => 0,
                typed => typed
                    .strip_prefix('+')
                    .unwrap_or(typed)
                    .parse::<i64>()
                    .ok()
                    .filter(|bonus| (-20..=40).contains(bonus))
                    .ok_or("Initiative must be a whole number from -20 to +40, such as +2.")?,
            })
        };
        let saved = &self.saved;
        let mut stats = Vec::new();
        if changed(hp, &saved.hp) {
            stats.push(("max_hp", creature_hp(hp)?));
        }
        if changed(armor_class, &saved.armor_class) {
            stats.push(("armor_class", creature_ac(armor_class)?));
        }
        if changed(initiative, &saved.initiative) {
            stats.push(("initiative", initiative_of(initiative)?));
        }
        let new_cr = cr.trim();
        let cr_changed = changed(cr, &saved.cr);
        if cr_changed && !new_cr.is_empty() && content::stat_blocks::challenge_xp(new_cr).is_none()
        {
            return Err("CR must be a challenge rating, such as 2 or 1/4.".into());
        }
        let path = if self.path.is_empty() {
            "new.md"
        } else {
            &self.path
        };
        let base = Entry::parse(path, &self.baseline)?;
        let stat =
            |value: i64| Value::Mapping(Mapping::from_iter([("value".into(), value.into())]));
        if whole {
            let mut stat_fields = Mapping::new();
            for (key, value) in stats {
                stat_fields.insert(key.into(), stat(value));
            }
            let mut creature = Mapping::new();
            if !new_cr.is_empty() {
                creature.insert(
                    "cr_text".into(),
                    content::stat_blocks::complete_challenge(new_cr).into(),
                );
            }
            let mut fields = Mapping::new();
            fields.insert("splat_id".into(), base.id.to_string().into());
            fields.insert("splat_kind".into(), "creature".into());
            fields.insert("splat_name".into(), name.trim().into());
            fields.insert("splat_creature".into(), Value::Mapping(creature));
            fields.insert("splat_stats".into(), Value::Mapping(stat_fields));
            return content::formats::write(path, &fields, body.as_str());
        }
        let text = if self.body_saved() {
            self.baseline.clone()
        } else {
            with_body(&self.baseline, body)
        };
        let entry = Entry::parse(path, &text)?;
        let mut changes = Vec::new();
        if !stats.is_empty() {
            let mut stat_fields = entry
                .fields
                .get("splat_stats")
                .cloned()
                .filter(Value::is_mapping)
                .unwrap_or_else(|| Value::Mapping(Mapping::new()));
            let stat_map = stat_fields.as_mapping_mut().ok_or("Missing stats")?;
            for (key, value) in stats {
                stat_map.insert(key.into(), stat(value));
            }
            changes.push(("splat_stats", Some(stat_fields)));
        }
        if *name != saved.name {
            changes.push(("splat_name", Some(name.trim().into())));
        }
        if cr_changed {
            let mut creature = entry
                .fields
                .get("splat_creature")
                .cloned()
                .filter(Value::is_mapping)
                .unwrap_or_else(|| Value::Mapping(Mapping::new()));
            let creature_fields = creature.as_mapping_mut().ok_or("Missing creature")?;
            let old = creature_fields
                .get("cr_text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match content::stat_blocks::with_challenge(old, new_cr) {
                Some(cr_text) => {
                    creature_fields.insert("cr_text".into(), cr_text.into());
                }
                None => {
                    creature_fields.remove("cr_text");
                }
            }
            changes.push(("splat_creature", Some(creature)));
        }
        if changes.is_empty() {
            return Ok(text);
        }
        content::formats::patch_model(&text, &changes)
    }
    fn save(
        &mut self,
        root: &std::path::Path,
    ) -> Result<splat_campaign::file_batch::FileAct<Option<String>, String>, String> {
        use splat_content_ui::file_act::save_entry;
        let text = self.text()?;
        if let Some(copy) = self.copy.as_mut() {
            Entry::parse(&copy.plan.relative, &text)?;
            copy.plan.text = text.clone();
            let (_, made) = copy.plan.save_act()?;
            self.path = copy.plan.relative.clone();
            self.copy = None;
            self.origin = design::save_row::DraftOrigin::Saved;
            self.baseline = text;
            self.saved = self.fields.clone();
            return Ok(made);
        }
        if self.origin == design::save_row::DraftOrigin::New {
            let path = named_note_path(root, MADE_UP_FOLDER, &self.fields.name, &BTreeSet::new())?;
            #[allow(
                clippy::disallowed_methods,
                reason = "create a creature in a free file"
            )]
            let (_, wrote) = save_entry(root, &path, None, &text)?;
            self.path = path;
            self.origin = design::save_row::DraftOrigin::Saved;
            self.baseline = text;
            self.saved = self.fields.clone();
            return Ok(wrote.into_act());
        }
        let folder = splat::content::read_folder(root)?;
        self.recovery.check(
            &disk::Files::new(root, &folder),
            &mut self.path,
            Some(&self.baseline),
            ("creature", &self.fields.name),
        )?;
        let text = self.text()?;
        #[allow(
            clippy::disallowed_methods,
            reason = "the creature editor owns this draft"
        )]
        let (entry, wrote) = save_entry(root, &self.path, Some(&self.baseline), &text)?;
        let body = entry.body.trim().to_owned();
        let _ = self.fields.body.replace(body);
        self.baseline = text;
        self.saved = self.fields.clone();
        self.recovery = Default::default();
        Ok(wrote.into_act())
    }
}

struct Creature {
    npc_stat: Option<Uuid>,
    unavailable: Option<String>,
    id: Uuid,
    name: String,
    lower: String,
    detail: String,
    hp_missing: bool,
    source: Option<String>,
    party: bool,
    origin: crate::lookup::Origin,
    member: Option<splat_party::members::Source>,
    linked: bool,
    character: Option<String>,
    facets: Option<Facets>,
    cr: Option<f64>,
}

impl Creature {
    fn can_repeat(&self) -> bool {
        !self.linked && self.npc_stat.is_none() && self.unavailable.is_none()
    }

    fn repeated_character(&self, slot: &Slot, seen: &mut BTreeSet<Uuid>) -> bool {
        self.linked && (!seen.insert(self.id) || slot.count() > 1)
    }

    fn order(&self) -> (bool, &str, crate::lookup::Origin, Uuid) {
        (!self.party, &self.lower, self.origin, self.id)
    }

    fn on_roster(&self, draft: &Draft, catalogue: &Catalogue) -> bool {
        if !self.linked && self.npc_stat.is_none() {
            return false;
        }
        draft.roster_entries(catalogue).any(|(id, name)| {
            self.linked && id == self.id
                || self.npc_stat == Some(id) && name == Some(self.name.as_str())
        })
    }

    fn run_creature(&self, catalogue: &Catalogue) -> Arc<crate::encounter_run::RunCreature> {
        let entry = |id| catalogue.entries[&id].entry.clone();
        Arc::new(crate::encounter_run::RunCreature {
            entry: Arc::new(entry(self.id)),
            npc_stat: self.npc_stat.map(entry),
            source: catalogue.run_source(self.npc_stat.unwrap_or(self.id)),
            lower: self.lower.clone(),
            detail: crate::library::presentation::list_subtitle(
                &self.detail,
                self.source.as_deref(),
            ),
            hp_missing: self.hp_missing,
        })
    }

    pub(crate) fn synced_sheet(&self) -> bool {
        matches!(
            self.member,
            Some(splat_party::members::Source::Linked { .. })
        )
    }
}

fn continue_rule(timeline: &crate::timeline::Book, id: Uuid) -> Option<&'static str> {
    if timeline.conflict() {
        return Some(crate::encounter_run::Run::UNSETTLED);
    }
    crate::encounter_run::continue_blocked(timeline.events(), timeline.unreadable().is_none(), id)
}

const STILL_READING: &str = "Still reading this campaign.";
const ADD_PARTICIPANTS_FIRST: &str = "Add participants first.";

pub fn max_hp(entry: &Entry, changed: Option<&Resolved>) -> Option<i64> {
    changed.map_or_else(|| entry.stat("max_hp"), |changed| changed.max_hp)
}

fn creature_detail(
    entry: &Entry,
    member: Option<&splat_party::members::Source>,
    changed: Option<&Resolved>,
) -> String {
    let challenge = crate::library::presentation::challenge_text(entry);
    let cr = challenge.and_then(|text| text.split_whitespace().next());
    let mut parts = Vec::new();
    match member {
        Some(splat_party::members::Source::Linked { .. }) => parts.push("Party copy".to_owned()),
        Some(splat_party::members::Source::ByHand { guest: false }) => {
            parts.push("Party".to_owned());
        }
        Some(splat_party::members::Source::ByHand { guest: true }) => {
            parts.push("Guest".to_owned());
        }
        None => {}
    }
    if let Some(cr) = cr {
        parts.push(format!("CR {cr}"));
        if let Some(xp) = challenge.and_then(splat::content::stat_blocks::challenge_xp) {
            parts.push(crate::difficulty::xp_words(xp));
        }
    }
    if let Some(hp) = max_hp(entry, changed) {
        parts.push(format!(
            "HP {}",
            model::starting_hp(hp, None, member.is_some())
        ));
    } else {
        parts.push(format!("{} {HP_NOT_SET}", design::icons::WARN));
    }
    if let Some(ac) =
        changed.map_or_else(|| entry.stat("armor_class"), |changed| changed.armor_class)
    {
        parts.push(format!("AC {ac}"));
    }
    parts.join(" · ")
}
fn slot_sheet<'a>(
    slot: &Slot,
    snapshot: &Snapshot,
    party: &'a Party,
) -> Option<&'a splat::character::EntitySnapshot> {
    let id = snapshot
        .catalogue
        .resolve_ref(slot.creature.as_ref()?)
        .ok()?;
    let creature = snapshot.creature_by_id(id)?;
    party.sheet(creature.character.as_deref()?)
}

fn campaign_party(
    campaign: &Campaign,
    catalogue: &Catalogue,
    creatures: &[Creature],
) -> BTreeMap<Uuid, Option<u64>> {
    let readable = creatures.iter().filter(|c| c.party).map(|creature| {
        let entry = &catalogue.entries[&creature.id].entry;
        let level = crate::difficulty::character_level(entry).flatten();
        (creature.id, level)
    });
    let unreadable = catalogue
        .unreadable
        .iter()
        .filter(|(_, note)| !note.duplicate)
        .filter(|(_, note)| {
            note.path.strip_prefix(&campaign.path).is_ok_and(|path| {
                fs::read_to_string(&note.path)
                    .is_ok_and(|text| splat_party::members::looks_like_member(path, &text))
            })
        })
        .map(|(id, _)| (*id, None));
    readable.chain(unreadable).collect()
}

fn roster_difficulty(
    setup: &Setup,
    catalogue: &Catalogue,
    known: &BTreeMap<String, String>,
    scale: &crate::difficulty::Scale,
    extra_foe: Option<&Entry>,
) -> crate::difficulty::Difficulty {
    let (mut party, mut party_names) = (Vec::new(), Vec::new());
    let (mut foes, mut foe_names) = (Vec::new(), Vec::new());
    let mut characters = BTreeSet::new();
    for slot in &setup.roster {
        let side = slot.side_now();
        let entry = slot.definition(catalogue);
        let count = usize::try_from(slot.count()).unwrap_or(1);
        let role = sides::encounter(&setup.sides, side);
        if role == Role::Party {
            match entry {
                Some(entry) => {
                    if let Some(level) = crate::difficulty::character_level(entry)
                        && characters.insert(entry.id)
                    {
                        party.push(level);
                        party_names.push(Some(entry.name.clone()));
                    }
                }
                None => {
                    party.extend(std::iter::repeat_n(None, count));
                    let name = slot
                        .creature
                        .as_ref()
                        .and_then(|reference| catalogue.unreadable_ref(reference))
                        .and_then(|note| {
                            Some(note.path.file_stem()?.to_string_lossy().into_owned())
                        });
                    party_names.extend(std::iter::repeat_n(name, count));
                }
            }
        } else if role == Role::Foe {
            let xp = entry.and_then(crate::difficulty::creature_xp);
            foes.extend(std::iter::repeat_n(xp, count));
            foe_names.extend(std::iter::repeat_n(roster_name(slot, entry, known), count));
        }
    }
    if let Some(entry) = extra_foe {
        foes.push(crate::difficulty::creature_xp(entry));
        foe_names.push(entry.name.clone());
    }
    let roster_party = !party.is_empty();
    scale.weigh(&party, foes).named(|what, at| match what {
        crate::difficulty::Unknown::Xp => foe_names.get(at).cloned(),
        crate::difficulty::Unknown::Level if roster_party => party_names.get(at).cloned()?,
        crate::difficulty::Unknown::Level => {
            let id = scale.party.keys().nth(at)?;
            catalogue
                .entries
                .get(id)
                .map(|entry| entry.entry.name.clone())
                .or_else(|| {
                    let path = &catalogue.unreadable.get(id)?.path;
                    Some(path.file_stem()?.to_string_lossy().into_owned())
                })
        }
    })
}

#[cfg(test)]
fn roster_summary(
    setup: &Setup,
    catalogue: &Catalogue,
    known: &BTreeMap<String, String>,
) -> crate::difficulty::Summary {
    model::encounter_roster(setup, catalogue, known, |_| false).1
}

const HP_NOT_SET: &str = "HP not set";

pub(crate) struct DetailPart<'a> {
    pub words: &'a str,
    pub(crate) hp_fault: bool,
}

impl DetailPart<'_> {
    pub fn color(&self) -> crate::design::Color {
        if self.hp_fault {
            colors().result.warning
        } else {
            colors().muted
        }
    }
}

pub(crate) fn detail_parts(detail: &str, hp_missing: bool) -> Vec<DetailPart<'_>> {
    let fault = format!("{} {HP_NOT_SET}", design::icons::WARN);
    let kept = stat_line(&fault);
    let mut marked = !hp_missing;
    detail
        .split(" · ")
        .map(|words| {
            let hp_fault = !marked && (words == fault || words == kept);
            marked |= hp_fault;
            DetailPart { words, hp_fault }
        })
        .collect()
}

fn stat_line(text: &str) -> String {
    text.split(" · ")
        .map(|part| part.replace(' ', "\u{a0}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

const MISSING_CREATURE: &str = "Not found. Its package entry was deleted.";

fn named_rows(names: &[String]) -> String {
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match counted.iter_mut().find(|(known, _)| known == name) {
            Some((_, count)) => *count += 1,
            None => counted.push((name, 1)),
        }
    }
    let rows: Vec<String> = counted
        .iter()
        .map(|(name, count)| match count {
            1 => format!("the {name} row"),
            count => format!("the {count} {name} rows"),
        })
        .collect();
    if rows.is_empty() {
        "those rows".to_owned()
    } else {
        splat_campaign::and_list(&rows)
    }
}

fn replace_deleted_rows(names: &[String]) -> String {
    let rows = named_rows(names);
    if names.len() == 1 {
        format!("Choose a replacement for {rows} before you save or start a fight.")
    } else {
        format!("Choose replacements for {rows} before you save or start a fight.")
    }
}

fn single_name(names: &[String]) -> Option<&str> {
    let (first, rest) = names.split_first()?;
    rest.iter().all(|name| name == first).then_some(first)
}

fn fix_unreadable_rows(names: &[String]) -> String {
    let rows = named_rows(names);
    if single_name(names).is_some() {
        format!("Fix the file of {rows} before you save or start a fight.")
    } else {
        format!("Fix the files of {rows} before you save or start a fight.")
    }
}

fn missing_creature_tone(unreadable: Option<&crate::content_workspace::UnreadableNote>) -> Tone {
    if unreadable.is_some_and(|note| !note.duplicate) {
        Tone::Error
    } else {
        Tone::Warning
    }
}

pub(super) fn creature_unreadable(
    catalogue: &crate::content_workspace::Catalogue,
    reference: &crate::content_workspace::EntryRef,
) -> bool {
    missing_creature_tone(catalogue.unreadable_ref(reference)) == Tone::Error
}

fn missing_creature_mark(
    unreadable: Option<&crate::content_workspace::UnreadableNote>,
) -> (&'static str, crate::design::Color) {
    match missing_creature_tone(unreadable) {
        Tone::Error => (icons::ERROR, colors().result.error),
        _ => (icons::WARN, colors().result.warning),
    }
}

fn roster_name(
    slot: &Slot,
    definition: Option<&Entry>,
    known: &BTreeMap<String, String>,
) -> String {
    groups::shown_name(&slot.overrides, roster_base_name(slot, definition, known))
}

fn roster_base_name(
    slot: &Slot,
    definition: Option<&Entry>,
    known: &BTreeMap<String, String>,
) -> String {
    definition
        .map(|entry| entry.name.clone())
        .or_else(|| {
            slot.creature
                .as_ref()
                .and_then(|reference| known.get(&reference.label()))
                .cloned()
        })
        .unwrap_or_else(|| "Missing creature".into())
}

fn shown_row_name(slot: &Slot, snapshot: &Snapshot) -> String {
    let definition = slot.definition(&snapshot.catalogue);
    roster_name(slot, definition, &snapshot.known_creature_names)
}

fn roster_row(index: usize, slot: &Slot, snapshot: &Snapshot) -> String {
    format!("Row {} ({})", index + 1, shown_row_name(slot, snapshot))
}

struct SeparatedNote {
    change: Arc<IdentityChange>,
    path: String,
}

impl splat_content_ui::file_act::Separated for SeparatedNote {
    fn write(&self) -> &crate::file_batch::FileAct<String, String> {
        self.change.0.act()
    }
}

use splat_content_ui::file_act::{Separation, SeparationOwner};

#[derive(Clone, Debug)]
struct SeparationFailure {
    root: std::path::PathBuf,
    path: String,
    words: String,
}

fn note_identity_changed(ctx: &StateContext) {
    ctx.set(crate::requests::ENCOUNTER_IDENTITY_CHANGED, true);
}

struct IdentityChange(crate::world::Change);

impl Clone for IdentityChange {
    fn clone(&self) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        IDENTITY_COPIES.with(|copies| copies.set(copies.get() + 1));
        Self(self.0.clone())
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static IDENTITY_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn replacement_matches<'a>(creatures: &'a [Creature], query: &str) -> Vec<&'a Creature> {
    replacement_indices(creatures, query)
        .into_iter()
        .take(5)
        .map(|at| &creatures[at])
        .collect()
}

fn replacement_indices(creatures: &[Creature], query: &str) -> Vec<usize> {
    let offered = creatures
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.linked)
        .inspect(|_| {
            #[cfg(any(test, feature = "test-support"))]
            REPLACEMENT_NAMES.with(|names| names.set(names.get() + 1));
        });
    if query.is_empty() {
        return offered.map(|(at, _)| at).collect();
    }
    let typed = crate::matching::Typed::new(query);
    let mut found: Vec<(crate::matching::Rank, crate::lookup::Origin, usize)> = offered
        .filter_map(|(at, c)| {
            let rank = typed.creature_as_typed(&c.lower, crate::matching::words(&c.lower))?;
            Some((rank, c.origin, at))
        })
        .collect();
    found.sort_by_key(|&(rank, origin, _)| (rank, origin));
    found.into_iter().map(|(.., at)| at).collect()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static REPLACEMENT_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn replacement_words(old: &str, rows: usize, new: &str) -> String {
    if rows > 1 {
        format!("{rows} {old} rows replaced with {new}.")
    } else {
        format!("{old} replaced with {new}.")
    }
}

fn replace_roster(
    roster: &mut [Slot],
    selected: usize,
    creature: Uuid,
    all: bool,
    snapshot: &Snapshot,
) -> (Vec<Slot>, Vec<Slot>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    let missing = roster[selected].creature.clone();
    for (i, slot) in roster.iter_mut().enumerate() {
        if i == selected || (all && slot.creature == missing) {
            before.push(slot.clone());
            let old_name = roster_name(slot, None, &snapshot.known_creature_names);
            slot.creature = Some(EntryRef::id(creature));
            slot.party_slot = None;
            slot.overrides.insert("name".into(), old_name.into());
            after.push(slot.clone());
        }
    }
    (before, after)
}

impl Draft {
    fn roster_entries(&self, catalogue: &Catalogue) -> impl Iterator<Item = (Uuid, Option<&str>)> {
        self.setup.roster.iter().filter_map(move |slot| {
            Some((
                slot.creature_id(Some(catalogue))?,
                slot.overrides.get("name").and_then(Value::as_str),
            ))
        })
    }

    fn slot_index(&self, key: &str) -> Option<usize> {
        self.setup.roster.iter().position(|slot| slot.key == key)
    }

    fn roster_position(&self, id: Uuid, catalogue: &Catalogue) -> Option<usize> {
        self.setup
            .roster
            .iter()
            .position(|slot| slot.creature_id(Some(catalogue)) == Some(id))
    }

    fn party_button(&self, snapshot: &Snapshot) -> model::PartyButton {
        let party = snapshot.run_party();
        if party.is_empty() {
            model::PartyButton::Add {
                blocked: Some("No saved party copies yet. Connect to D&D Beyond in Settings."),
            }
        } else if party.iter().any(|c| {
            self.roster_position(c.entry.id, &snapshot.catalogue)
                .is_none()
        }) {
            model::PartyButton::Add { blocked: None }
        } else {
            model::PartyButton::InRoster
        }
    }
}

#[derive(Clone, Copy)]
struct SearchList<'a> {
    catalogue: &'a Catalogue,
    creatures: &'a [Creature],
    unlinked: bool,
    revision: Uuid,
}

impl<'a> SearchList<'a> {
    fn creatures(self) -> impl Iterator<Item = &'a Creature> {
        self.creatures
            .iter()
            .filter(move |c| !self.unlinked || !c.linked)
    }
}

#[derive(Clone, PartialEq)]
struct SearchKey {
    list: Uuid,
    unlinked: bool,
    query: String,
    filter: Filter,
    sort: ResultSort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultSort {
    #[default]
    Name,
    Cr,
    Recent,
}

struct SearchRanked {
    key: SearchKey,
    on_roster: Vec<(Uuid, Option<String>)>,
    rows: Arc<Vec<model::ResultRow>>,
    has_unavailable: bool,
    as_typed: usize,
}

impl SearchRanked {
    fn rank(key: SearchKey, list: SearchList<'_>, roster: Option<&Draft>, recent: &[Uuid]) -> Self {
        let already = |c: &Creature| roster.is_some_and(|draft| c.on_roster(draft, list.catalogue));
        let on_roster = roster.map_or_else(Vec::new, |draft| {
            #[cfg(any(test, feature = "test-support"))]
            ROSTER_COPIES.with(|copies| copies.set(copies.get() + 1));
            draft
                .roster_entries(list.catalogue)
                .map(|(id, name)| (id, name.map(str::to_owned)))
                .collect()
        });
        let filter = &key.filter;
        let parsed = Query::parse(&key.query);
        let typed = crate::matching::Typed::new(&parsed.words);
        let query = &key.query;
        let mut ranked: Vec<(crate::matching::Rank, usize)> = list
            .creatures
            .iter()
            .enumerate()
            .filter(|(_, c)| !list.unlinked || !c.linked)
            .filter(|(_, c)| {
                #[cfg(any(test, feature = "test-support"))]
                SEARCH_RANKED.with(|ranked| ranked.set(ranked.get() + 1));
                let facets = c.facets.as_ref();
                parsed.accepts_facts(facets)
                    && (filter.is_empty() || facets.is_some_and(|f| filter.matches(f)))
                    && (!query.is_empty() || !c.party || !already(c))
            })
            .filter_map(|(at, c)| {
                if parsed.words.is_empty() {
                    return Some((crate::matching::Rank::typed(0), at));
                }
                let facts = c
                    .facets
                    .as_ref()
                    .is_some_and(|f| parsed.words_in(&c.name, f));
                let name = typed.creature(&c.lower, crate::matching::words(&c.lower));
                Some((crate::matching::with_other(name, facts)?, at))
            })
            .collect();
        if !parsed.words.is_empty() {
            ranked.sort_by_key(|&(rank, at)| (rank, list.creatures[at].origin));
        }
        let as_typed = ranked.iter().take_while(|(rank, _)| !rank.typo).count();
        match key.sort {
            ResultSort::Name => {}
            ResultSort::Cr => ranked.sort_by(|&(ra, a), &(rb, b)| {
                let cr = |at: usize| list.creatures[at].cr.unwrap_or(f64::INFINITY);
                ra.typo.cmp(&rb.typo).then_with(|| cr(a).total_cmp(&cr(b)))
            }),
            ResultSort::Recent => ranked.sort_by_cached_key(|&(rank, at)| {
                let position = recent.iter().position(|id| *id == list.creatures[at].id);
                (rank.typo, position.unwrap_or(recent.len()))
            }),
        }
        let rows: Vec<_> = ranked
            .into_iter()
            .map(|(_, at)| {
                let creature = &list.creatures[at];
                model::ResultRow::of(creature, already(creature))
            })
            .collect();
        Self {
            key,
            on_roster,
            has_unavailable: rows.iter().any(|row| row.unavailable.is_some()),
            rows: Arc::new(rows),
            as_typed,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SEARCH_RANKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ROSTER_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static FILTER_CHOICES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
struct NpcNames(BTreeMap<Uuid, BTreeSet<String>>);

impl NpcNames {
    fn find(&self, id: Uuid, name: Option<&str>) -> Option<&str> {
        Some(self.0.get(&id)?.get(name?)?.as_str())
    }

    fn run_entry(&self, catalogue: &Catalogue, id: Uuid, name: Option<&str>) -> Entry {
        let entry = catalogue.run_entry(id);
        match self.find(id, name) {
            Some(npc) => crate::world::npc_definition(entry, npc),
            None => entry,
        }
    }
}

enum CheckedRoster<'a> {
    Current(&'a Snapshot),
    Fresh(Box<Snapshot>),
}

impl std::ops::Deref for CheckedRoster<'_> {
    type Target = Snapshot;
    fn deref(&self) -> &Snapshot {
        match self {
            Self::Current(snapshot) => snapshot,
            Self::Fresh(snapshot) => snapshot,
        }
    }
}

struct Snapshot {
    campaign: Uuid,
    revision: Uuid,
    catalogue: Arc<Catalogue>,
    known_creature_names: BTreeMap<String, String>,
    claimed_paths: std::collections::HashSet<String>,
    entry_names: std::collections::HashSet<String>,
    creatures: Vec<Creature>,
    npc_names: NpcNames,
    templates: Templates,
    previews: std::collections::HashMap<String, model::Preview>,
    issues: Vec<String>,
    saved_options: crate::encounter_settings::Options,
    campaign_text: String,
    runs: runs::Rows,
    run_index: crate::encounter_run::RunIndex,
    unread_files: imbl::OrdMap<std::path::PathBuf, crate::encounter_run::UnreadRunFile>,
    runs_seen: splat_campaign::changes::Seen,
    basis: Option<reading::Basis>,
    runs_read: crate::design::memo::Revised<()>,
    runs_unread: Option<crate::encounter_run::RunFolderFault>,
    runs_missing: Option<crate::encounter_run::RunFolderFault>,
    groups: groups::GroupList,
    group_links: content::formats::Readable,
    plan_groups: Vec<Arc<crate::encounter_run::RunGroup>>,
    run_creatures: OnceLock<Arc<RunCreatures>>,
    run_party: OnceLock<Arc<Vec<Arc<crate::encounter_run::RunCreature>>>>,
    by_id: OnceLock<std::collections::HashMap<Uuid, usize>>,
    scale: Arc<crate::difficulty::Scale>,
}
#[cfg(any(test, feature = "test-support"))]
pub fn load_for_bench(campaign: &Campaign, modules: &[Module]) -> Result<(), String> {
    Snapshot::load(campaign, modules).map(drop)
}

impl Snapshot {
    fn keep_known_names(&mut self, old: &Self) {
        for (reference, name) in &old.known_creature_names {
            self.known_creature_names
                .entry(reference.clone())
                .or_insert_with(|| name.clone());
        }
    }
    fn runs_directory(&self, campaign: &Campaign) -> Result<std::path::PathBuf, String> {
        self.saved_options.directory(campaign)
    }
    fn after_add(&self, setup: &Setup, id: Uuid) -> String {
        let stat = self.stat_id(id);
        let extra = self.catalogue.entries.get(&stat).map(|item| &item.entry);
        let after = roster_difficulty(
            setup,
            &self.catalogue,
            &self.known_creature_names,
            &self.scale,
            extra,
        );
        if extra.is_none() {
            return "XP not known".into();
        }
        Self::starting_words(after)
    }

    fn starting_words(after: crate::difficulty::Difficulty) -> String {
        if after.unknown > 0 {
            "XP not known".into()
        } else if let Some(rating) = after.rating {
            rating.form(false)
        } else {
            crate::difficulty::xp_words(after.xp)
        }
    }

    fn stat_id(&self, id: Uuid) -> Uuid {
        self.creature_by_id(id)
            .and_then(|row| row.npc_stat)
            .unwrap_or(id)
    }
    fn creature_by_id(&self, id: Uuid) -> Option<&Creature> {
        let by_id = self.by_id.get_or_init(|| {
            self.creatures
                .iter()
                .enumerate()
                .map(|(at, creature)| (creature.id, at))
                .collect()
        });
        by_id.get(&id).map(|&at| &self.creatures[at])
    }
    fn creature_of_file(
        &self,
        file: &splat_content_ui::lookup::EntryFile,
    ) -> Result<&Creature, &'static str> {
        use splat_content_ui::lookup::Folder;
        if file.heading.is_some() {
            return Err("A heading cannot join the roster.");
        }
        const COPY: &str = "Another file has this entry’s id. Repair the copy first.";
        const OTHER: &str = "Only creatures can join the roster.";
        if file.folder == Folder::Campaign && self.claimed_paths.contains(&file.path) {
            return Err(COPY);
        }
        let indexed = self.catalogue.entries.get(&file.id).ok_or(OTHER)?;
        let folder = if indexed.private {
            Folder::Campaign
        } else if self.catalogue.modules.first().map(|module| module.id) == Some(indexed.owner) {
            Folder::Builtin
        } else {
            Folder::Package(indexed.owner)
        };
        if indexed.entry.path != file.path || folder != file.folder {
            return Err(COPY);
        }
        self.creature_by_id(file.id)
            .ok_or(if indexed.entry.kind == "creature" {
                "This campaign does not use that creature."
            } else {
                OTHER
            })
    }
    fn search_list(&self, unlinked: bool) -> SearchList<'_> {
        SearchList {
            catalogue: &self.catalogue,
            creatures: &self.creatures,
            unlinked,
            revision: self.revision,
        }
    }
    fn npc_name_for(&self, entry: &Entry, overrides: &Mapping) -> Option<&str> {
        self.npc_names
            .find(entry.id, overrides.get("name").and_then(Value::as_str))
    }
    fn run_creatures(&self) -> &Arc<RunCreatures> {
        self.run_creatures.get_or_init(|| {
            Arc::new(RunCreatures::new(
                self.creatures
                    .iter()
                    .filter(|creature| !creature.linked && creature.unavailable.is_none())
                    .map(|creature| creature.run_creature(&self.catalogue))
                    .collect(),
            ))
        })
    }

    fn run_party(&self) -> &Arc<Vec<Arc<crate::encounter_run::RunCreature>>> {
        self.run_party.get_or_init(|| {
            Arc::new(
                self.creatures
                    .iter()
                    .filter(|creature| creature.member.is_some())
                    .map(|creature| creature.run_creature(&self.catalogue))
                    .collect(),
            )
        })
    }

    fn load(campaign: &Campaign, modules: &[Module]) -> Result<Self, String> {
        let mut snapshot = Self::roster(campaign, modules)?;
        snapshot.load_runs(campaign);
        Ok(snapshot)
    }

    fn roster(campaign: &Campaign, modules: &[Module]) -> Result<Self, String> {
        let document = CampaignDocument::load_with_modules(campaign, modules)?;
        let catalogue = Catalogue::load(modules, Some(campaign))?;
        Self::from_catalogue(campaign, document, catalogue)
    }

    fn from_catalogue(
        campaign: &Campaign,
        document: CampaignDocument,
        catalogue: Arc<Catalogue>,
    ) -> Result<Self, String> {
        let closure = catalogue.closure(&document.selections, campaign.id);
        let main_source = crate::content_workspace::builtin_manifest().id;
        let mut creatures: Vec<_> = catalogue
            .entries
            .iter()
            .filter(|(id, e)| {
                e.entry.kind == "creature"
                    && ((e.private && e.owner == campaign.id)
                        || closure.direct.contains(id)
                        || closure.required.contains_key(id))
            })
            .map(|(id, e)| {
                let member = e
                    .private
                    .then(|| {
                        splat_party::members::source(
                            &e.entry,
                            campaign.dndbeyond_campaign_id.as_deref(),
                        )
                    })
                    .flatten();
                let party = member.is_some();
                Creature {
                    npc_stat: None,
                    unavailable: None,
                    id: *id,
                    name: e.entry.name.clone(),
                    lower: e.entry.name.to_lowercase(),
                    facets: Facets::of(&e.entry),
                    detail: creature_detail(&e.entry, member.as_ref(), None),
                    cr: crate::library::presentation::challenge_text(&e.entry)
                        .and_then(|text| text.split_whitespace().next())
                        .and_then(splat::content::creature_filter::challenge_value),
                    hp_missing: max_hp(&e.entry, None).is_none(),
                    origin: crate::lookup::entry_origin(Some(&e.entry), e.private),
                    source: match (party, e.private) {
                        (true, _) => None,
                        (false, true) => Some("Campaign".to_owned()),
                        (false, false) if e.owner == main_source => None,
                        (false, false) => Some(catalogue.package_label(e.owner)),
                    },
                    party,
                    linked: party || e.entry.fields.contains_key("splat_external"),
                    character: match &member {
                        Some(splat_party::members::Source::Linked { character_id }) => {
                            Some(character_id.clone())
                        }
                        Some(splat_party::members::Source::ByHand { .. }) | None => None,
                    },
                    member,
                }
            })
            .collect();
        let stats: std::collections::HashMap<_, _> = creatures
            .iter()
            .filter(|c| !c.linked)
            .map(|c| (c.id, c))
            .collect();
        let mut npc_names = NpcNames::default();
        let npcs: Vec<_> = crate::lookup::world_stat_blocks(&catalogue)
            .filter_map(|(entry, value, id)| {
                let npc = &entry.entry;
                if let Some(id) = id
                    && crate::world::world_type(npc) == crate::world::WorldType::NPC
                {
                    npc_names.0.entry(id).or_default().insert(npc.name.clone());
                }
                if !catalogue.entries.contains_key(&npc.id)
                    || !(entry.private && entry.owner == campaign.id
                        || closure.direct.contains(&npc.id)
                        || closure.required.contains_key(&npc.id))
                {
                    return None;
                }
                let stat = id.and_then(|id| stats.get(&id).copied());
                let unavailable = stat.is_none().then(|| {
                    let name = crate::world::link_name(value, "This NPC’s");
                    format!("{name} stat block not found")
                });
                Some(Creature {
                    npc_stat: stat.map(|stat| stat.id),
                    unavailable: unavailable.clone(),
                    id: npc.id,
                    name: npc.name.clone(),
                    lower: npc.name.to_lowercase(),
                    detail: stat.map_or_else(
                        || unavailable.clone().unwrap_or_default(),
                        |stat| format!("NPC · as {} · {}", stat.name, stat.detail),
                    ),
                    hp_missing: stat.is_some_and(|stat| stat.hp_missing),
                    facets: stat.and_then(|stat| stat.facets.clone()),
                    cr: stat.and_then(|stat| stat.cr),
                    origin: crate::lookup::entry_origin(Some(npc), entry.private),
                    source: None,
                    party: false,
                    member: None,
                    linked: false,
                    character: None,
                })
            })
            .collect();
        creatures.extend(npcs);
        creatures.sort_by(|a, b| a.order().cmp(&b.order()));
        let options = crate::encounter_settings::Options::from_document(
            campaign, &catalogue, &document, &closure,
        )?;
        let scale = crate::difficulty::Scale {
            budgets: crate::encounter_settings::xp_budgets(campaign, &catalogue, &closure),
            party: campaign_party(campaign, &catalogue, &creatures),
            stated: options.rules.weigh_for,
        };
        let mut known_creature_names = BTreeMap::new();
        for creature in &creatures {
            known_creature_names.insert(creature.id.to_string(), creature.name.clone());
            if let Some(key) = catalogue
                .entries
                .get(&creature.id)
                .and_then(|e| e.entry.key.as_ref())
            {
                known_creature_names.insert(key.clone(), creature.name.clone());
            }
        }
        let synced: BTreeSet<_> = creatures
            .iter()
            .filter(|c| c.synced_sheet())
            .map(|c| c.id)
            .collect();
        let mut previews = std::collections::HashMap::new();
        let templates: Vec<_> = catalogue
            .entries
            .values()
            .filter(|e| e.private && e.owner == campaign.id && e.entry.kind == "encounter")
            .map(|e| {
                let setup = e
                    .entry
                    .fields
                    .get("splat_encounter")
                    .and_then(|setup| serde_yaml_ng::from_value::<Setup>(setup.clone()).ok());
                let difficulty = setup
                    .as_ref()
                    .map(|setup| {
                        roster_difficulty(setup, &catalogue, &known_creature_names, &scale, None)
                    })
                    .unwrap_or_default();
                let summary = setup.as_ref().map(|setup| {
                    let (preview, parts) = model::Preview::encounter(
                        &e.entry,
                        setup,
                        &catalogue,
                        &known_creature_names,
                        |id| synced.contains(&id),
                    );
                    previews.insert(e.entry.path.clone(), preview);
                    history::Roster::new(parts, setup.roster.len(), &difficulty)
                });
                Template {
                    path: e.entry.path.clone(),
                    id: e.entry.id,
                    name: e.entry.name.clone(),
                    summary,
                    difficulty,
                    repeatable: setup.is_some_and(|setup| setup.repeatable),
                    seen: catalogue
                        .text_of(e.entry.id)
                        .map(|text| crate::file_batch::Print::of(text.as_bytes())),
                }
            })
            .collect();
        let templates = Templates::new(templates);
        let issues: Vec<String> = catalogue
            .errors
            .iter()
            .chain(&closure.errors)
            .cloned()
            .collect();
        let entry_names = catalogue
            .entries
            .values()
            .map(|indexed| indexed.entry.name.trim().to_lowercase())
            .collect();
        let mut snapshot = Self {
            campaign: campaign.id,
            revision: Uuid::new_v4(),
            groups: groups::GroupList::default(),
            group_links: content::formats::Readable::new(
                catalogue
                    .campaign_files
                    .iter()
                    .flat_map(|folder| &folder.entries),
            ),
            plan_groups: Vec::new(),
            known_creature_names,
            claimed_paths: catalogue
                .duplicate_world()
                .map(|e| e.entry.path.clone())
                .collect(),
            entry_names,
            npc_names,
            run_creatures: OnceLock::new(),
            run_party: OnceLock::new(),
            by_id: OnceLock::new(),
            scale: Arc::new(scale),
            saved_options: options,
            campaign_text: document.text,
            runs: runs::Rows::default(),
            run_index: Default::default(),
            unread_files: Default::default(),
            runs_seen: splat_campaign::changes::Seen::begin([]),
            basis: None,
            runs_read: crate::design::memo::Revised::new(()),
            runs_unread: None,
            runs_missing: None,
            catalogue,
            creatures,
            templates,
            previews,
            issues,
        };
        let groups = groups::load(&snapshot, campaign.id);
        snapshot.plan_groups =
            groups::plan_offer(&groups, &groups::claimed(&snapshot.catalogue, campaign.id));
        snapshot.previews.extend(
            groups
                .iter()
                .map(|group| (group.path.clone(), model::Preview::group(group))),
        );
        snapshot.groups = groups::GroupList::new(groups, &snapshot.catalogue);
        Ok(snapshot)
    }

    fn load_runs(&mut self, campaign: &Campaign) {
        let directory = self.runs_directory(campaign);
        self.runs_seen = splat_campaign::changes::Seen::begin(
            directory
                .as_deref()
                .ok()
                .map(|path| (path, &splat_campaign::changes::ANY)),
        );
        let read = directory
            .map_err(crate::encounter_run::RunFolderFault::Setting)
            .and_then(|dir| self.run_index.files().list(&dir, campaign.id));
        let missing = matches!(read, Err(crate::encounter_run::RunFolderFault::Missing(_)))
            && !crate::sessions::folder(campaign)
                .ok()
                .and_then(|folder| fs::read_to_string(folder.join("Timeline.md")).ok())
                .is_some_and(|text| {
                    text.lines()
                        .any(|line| line.trim_start().starts_with("run:"))
                });
        self.take_run_list(read, missing);
    }
    fn take_run_list(
        &mut self,
        read: Result<crate::encounter_run::RunFolder, crate::encounter_run::RunFolderFault>,
        missing: bool,
    ) {
        self.runs_missing = None;
        self.runs_unread = None;
        self.runs_read.revise(|_| crate::design::memo::Changed::Yes);
        match read {
            Ok(folder) => {
                self.runs = folder.runs;
                self.unread_files = folder.unread;
            }
            Err(error) => {
                self.runs = runs::Rows::failed(error.clone());
                self.unread_files = Default::default();
                if missing {
                    self.runs_missing = Some(error);
                } else {
                    self.runs_unread = Some(error);
                }
            }
        }
    }
    fn encounter_choices(&self) -> impl Iterator<Item = (Uuid, &str)> {
        self.templates.iter().map(|template| {
            #[cfg(test)]
            CHOICES_WALKED.with(|walked| walked.set(walked.get() + 1));
            (template.id, template.name.as_str())
        })
    }
}
#[cfg(test)]
thread_local! {
    static CHOICES_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DraftResult {
    Row,
    Group,
    Replacement,
    RemovedRow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditorOwner {
    root: std::path::PathBuf,
    draft: Uuid,
    kind: DraftResult,
    slot: String,
}

design::results::result_scope!(EditorOwner, root: std::path::Path);

struct EditorMark {
    owner: EditorOwner,
    draft: results_key::KeyWatch,
    undo: DraftUndo,
}

#[derive(Clone)]
enum Addition {
    Named(String),
    Party,
    Group(String),
}

#[derive(Clone)]
struct RowPlace<K> {
    index: usize,
    before: Option<K>,
    after: Option<K>,
}

impl<K: Clone + Eq> RowPlace<K> {
    fn at<R>(rows: &[R], index: usize, key: impl Fn(&R) -> &K) -> Self {
        Self {
            index,
            before: index
                .checked_sub(1)
                .and_then(|at| rows.get(at))
                .map(&key)
                .cloned(),
            after: rows.get(index + 1).map(key).cloned(),
        }
    }

    fn restore<R>(&self, rows: &mut Vec<R>, row: R, key: impl Fn(&R) -> &K) {
        let find = |id: &K| rows.iter().position(|row| key(row) == id);
        let at = self
            .after
            .as_ref()
            .and_then(find)
            .or_else(|| self.before.as_ref().and_then(find).map(|at| at + 1))
            .unwrap_or(self.index.min(rows.len()));
        rows.insert(at, row);
    }
}

#[derive(Clone)]
enum DraftUndo {
    Increased {
        name: String,
        row: Box<Slot>,
    },
    Added {
        name: Addition,
        rows: Vec<Slot>,
    },
    CopiedGroup {
        key: Uuid,
        name: String,
        untouched: std::sync::Weak<()>,
    },
    RemovedGroup {
        index: usize,
        group: Box<GroupDraft>,
    },
    MovedGroup {
        key: Uuid,
        watch: results_key::KeyWatch,
        name: String,
        from: Option<EntryRef>,
        destination: String,
    },
    Replacement {
        before: Vec<Slot>,
        after: Vec<Slot>,
        words: String,
        replaced: String,
    },
    MovedRow {
        place: RowPlace<String>,
        row: Box<Slot>,
        name: String,
    },
    RemovedRow {
        place: RowPlace<String>,
        slot: Box<Slot>,
        sides: Mapping,
        name: String,
    },
}

fn row_places<'a, K: Copy + Eq + std::hash::Hash>(
    adds: impl Iterator<Item = (K, &'a str)>,
    rows: impl Iterator<Item = (K, usize, Option<&'a GroupDraft>)>,
) -> std::collections::HashMap<K, String> {
    let mut first = std::collections::HashMap::new();
    let mut repeated = std::collections::HashSet::new();
    for (key, name) in adds {
        if let Some(earlier) = first.insert(name, key) {
            repeated.insert(earlier);
            repeated.insert(key);
        }
    }
    let mut places = std::collections::HashMap::new();
    if !repeated.is_empty() {
        for (key, at, group) in rows {
            if repeated.contains(&key) {
                let place = match group {
                    Some(group) => format!("row {} in {}", at + 1, group.name()),
                    None => format!("row {}", at + 1),
                };
                places.insert(key, place);
            }
        }
    }
    places
}

fn row_step(
    verb: design::outcome::Verb,
    name: &str,
    place: Option<String>,
) -> design::outcome::UndoStep {
    let step = design::outcome::UndoStep::of(verb, name);
    match place {
        Some(place) => step.tell_apart(place),
        None => step,
    }
}

impl DraftUndo {
    fn named_row(&self) -> Option<(&str, &str)> {
        match self {
            Self::Added {
                name: Addition::Named(name) | Addition::Group(name),
                rows,
            } => Some((&rows[0].key, name)),
            Self::Increased { name, row } | Self::MovedRow { name, row, .. } => {
                Some((&row.key, name))
            }
            _ => None,
        }
    }

    fn kind(&self) -> DraftResult {
        match self {
            Self::Added { .. } | Self::Increased { .. } | Self::MovedRow { .. } => DraftResult::Row,
            Self::CopiedGroup { .. } | Self::RemovedGroup { .. } | Self::MovedGroup { .. } => {
                DraftResult::Group
            }
            Self::Replacement { .. } => DraftResult::Replacement,
            Self::RemovedRow { .. } => DraftResult::RemovedRow,
        }
    }
    fn slot(&self) -> String {
        match self {
            Self::Added { rows, .. } | Self::Replacement { after: rows, .. } => rows[0].key.clone(),
            Self::Increased { row, .. } | Self::MovedRow { row, .. } => row.key.clone(),
            Self::RemovedRow { slot, .. } => slot.key.clone(),
            Self::RemovedGroup { group, .. } => group.results_key().to_string(),
            Self::CopiedGroup { key, .. } | Self::MovedGroup { key, .. } => key.to_string(),
        }
    }
    fn holds(&self, draft: &Draft) -> bool {
        match self {
            Self::Added { rows, .. } | Self::Replacement { after: rows, .. } => {
                rows.iter().all(|row| draft.setup.roster.contains(row))
            }
            Self::Increased { row, .. } | Self::MovedRow { row, .. } => {
                draft.setup.roster.contains(row)
            }
            Self::CopiedGroup { untouched, .. } => untouched.strong_count() > 0,
            Self::MovedGroup { watch, .. } => watch.alive(),
            Self::RemovedGroup { .. } | Self::RemovedRow { .. } => true,
        }
    }
    fn outcome(&self, place: Option<String>) -> design::outcome::KeptOutcome<FooterPress> {
        use design::outcome::{KeptOutcome, Notice, Said, UndoStep, Verb};
        match self {
            Self::CopiedGroup { name, .. } => {
                Said::new(crate::sentence!("Copied “{}” for later.", name))
                    .undo(
                        UndoStep::of(Verb::Copy, name.clone()).pressed_as(FooterPress::UndoEditor),
                    )
                    .into()
            }
            Self::MovedGroup {
                name, destination, ..
            } => {
                let (subject, object) = match name.trim() {
                    "" => ("This group", "group"),
                    name => (name, name),
                };
                let words = format!("{subject} moves to {destination} when you save.");
                KeptOutcome::Notice(
                    Notice::new(outcome_words(&words)),
                    UndoStep::of(Verb::Move, object).pressed_as(FooterPress::UndoEditor),
                )
            }
            Self::RemovedGroup { group, .. } => {
                let (words, step) = if group.file_gone() {
                    (
                        disk::removed_with_draft(&group.name()),
                        UndoStep::of(Verb::Remove, group.name()),
                    )
                } else {
                    (
                        "Save to delete the group file.".to_owned(),
                        UndoStep::of(Verb::Delete, "group"),
                    )
                };
                KeptOutcome::Notice(
                    Notice::new(outcome_words(&words)),
                    step.pressed_as(FooterPress::UndoEditor),
                )
            }
            Self::Replacement {
                words, replaced, ..
            } => Said::new(outcome_words(words))
                .undo(
                    UndoStep::of(Verb::Replace, replaced.clone())
                        .pressed_as(FooterPress::UndoEditor),
                )
                .into(),
            Self::Increased { name, row } => Said::new(crate::sentence!(
                "Added “{}”. Count is now {}.",
                name,
                row.count()
            ))
            .undo(row_step(Verb::Add, name, place).pressed_as(FooterPress::UndoEditor))
            .into(),
            Self::Added { name, .. } => {
                let (words, object) = match name {
                    Addition::Named(name) => (crate::sentence!("Added “{}”.", name), name.clone()),
                    Addition::Party => (crate::sentence!("Added the party."), "party".to_owned()),
                    Addition::Group(name) => (
                        match &place {
                            Some(rows) => {
                                crate::sentence!("Added “{}” to the roster ({}).", name, rows)
                            }
                            None => crate::sentence!("Added “{}” to the roster.", name),
                        },
                        format!("{name} to the roster"),
                    ),
                };
                Said::new(words)
                    .undo(row_step(Verb::Add, &object, place).pressed_as(FooterPress::UndoEditor))
                    .into()
            }
            Self::MovedRow { name, .. } => Said::new(crate::sentence!("Moved “{}”.", name))
                .undo(row_step(Verb::Move, name, place).pressed_as(FooterPress::UndoEditor))
                .into(),
            Self::RemovedRow { name, .. } => Said::new(crate::sentence!("Removed “{}”.", name))
                .undo(UndoStep::of(Verb::Remove, name.clone()).pressed_as(FooterPress::UndoEditor))
                .into(),
        }
    }
}

impl design::results::Kept for EditorMark {
    type Owner = EditorOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> EditorOwner {
        self.owner.clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum KeptResult {
    Discarded,
    GroupDiscarded,
    Removed(Removal),
    Duplicated(Removal),
    Ready(Removal),
    CreatureMade(Removal),
    CreatureDiscarded,
    Saved,
    RulesDiscarded,
    FolderDiscarded(CombatFolder),
    HouseRuleMade,
}

struct KeptReady {
    name: String,
    path: String,
    act: crate::file_batch::FileAct,
}

struct Duplicated {
    group: bool,
    path: String,
    made: splat_campaign::file_batch::FileAct<Option<String>, String>,
    name: String,
    from: String,
    groups_left: usize,
}

impl Duplicated {
    fn undo(&self, root: &std::path::Path) -> Result<(), String> {
        let file = note_path(root, &self.path)?;
        if self
            .made
            .files()
            .last()
            .is_none_or(|change| change.path != file)
        {
            return Err("The campaign changed. Nothing was undone.".into());
        }
        self.made
            .undo_with(|_, _| splat_campaign::file_batch::Action::RemoveEncounter(&self.name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Removal(Uuid);

#[derive(Clone, Copy, PartialEq, Eq)]
enum RemovalView {
    List,
    Editor(Option<Removal>),
    Group(Option<Removal>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeptOwner {
    root: std::path::PathBuf,
    kind: KeptResult,
}

design::results::result_scope!(KeptOwner, root: std::path::Path);

struct KeptMark(KeptOwner);

impl design::results::Kept for KeptMark {
    type Owner = KeptOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> KeptOwner {
        self.0.clone()
    }
}

fn discard_outcome<A>(name: String, gone: bool, undo: A) -> design::outcome::KeptOutcome<A> {
    use design::outcome::{KeptOutcome, Notice, UndoStep, Verb};
    if gone {
        KeptOutcome::Notice(
            Notice::new(crate::sentence!(
                "Removed “{}” and discarded its draft.",
                name
            )),
            UndoStep::of(Verb::Remove, name).pressed_as(undo),
        )
    } else {
        KeptOutcome::Notice(
            Notice::new(design::outcome::discarded_draft(&name)),
            UndoStep::of(Verb::Discard, name).pressed_as(undo),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
enum EncounterFault {
    Failed(String),
    RunFolder(crate::encounter_run::RunFolderFault),
    SeparationFailed(String),
    FileWarning(String),
    RunsLeft(String),
    FileFlag(String, Tone),
    Invalid(String),
    PreviousCampaignDraft,
    StartRefused(design::results::Refusal),
}

#[derive(Clone, Debug, PartialEq)]
enum EditorMessage {
    Failed(String),
    Refused(Invalid),
}

struct FreshRead {
    snapshot: Snapshot,
    basis: reading::Basis,
}

impl FreshRead {
    fn make(campaign: &Campaign, modules: &[Module]) -> Result<Self, String> {
        let basis = reading::Basis::begin(reading::Inputs { campaign, modules });
        Ok(Self {
            snapshot: Snapshot::roster(campaign, modules)?,
            basis,
        })
    }
}

enum ActFault<R = Invalid> {
    Failed(String),
    Refused { refusal: R, read: Box<FreshRead> },
}

impl<R> From<String> for ActFault<R> {
    fn from(words: String) -> Self {
        Self::Failed(words)
    }
}

impl<R> From<&str> for ActFault<R> {
    fn from(words: &str) -> Self {
        Self::Failed(words.to_owned())
    }
}

impl<R: std::fmt::Debug> std::fmt::Debug for ActFault<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(words) => f.debug_tuple("Failed").field(words).finish(),
            Self::Refused { refusal, .. } => f.debug_tuple("Refused").field(refusal).finish(),
        }
    }
}

impl ActFault {
    fn into_text(self) -> String {
        match self {
            Self::Failed(words) => words,
            Self::Refused { refusal, .. } => refusal.text,
        }
    }
}

impl EditorMessage {
    fn text(&self) -> &str {
        match self {
            Self::Failed(words) => words,
            Self::Refused(invalid) => &invalid.text,
        }
    }

    fn into_text(self) -> String {
        match self {
            Self::Failed(words) => words,
            Self::Refused(invalid) => invalid.text,
        }
    }

    fn fault(self) -> EncounterFault {
        match self {
            Self::Failed(words) => EncounterFault::Failed(words),
            Self::Refused(invalid) => {
                let found = invalid.diagnosis();
                EncounterFault::refusal(invalid.text, &found)
            }
        }
    }
}

impl EncounterFault {
    fn refusal(words: String, found: &design::save_row::Diagnosis<'_>) -> Self {
        match found.tone() {
            Some(Tone::Error) => Self::Failed(words),
            _ => Self::Invalid(words),
        }
    }
}

impl design::outcome::Fault for EncounterFault {
    fn severity(&self) -> design::outcome::Severity {
        match self {
            Self::Failed(_) => design::outcome::Severity::NotSaved,
            Self::FileFlag(_, Tone::Error) => design::outcome::Severity::CannotRead,
            Self::RunFolder(fault) => fault.severity(),
            Self::SeparationFailed(_)
            | Self::FileWarning(_)
            | Self::RunsLeft(_)
            | Self::FileFlag(..)
            | Self::Invalid(_)
            | Self::PreviousCampaignDraft => design::outcome::Severity::NeedsFixing,
            Self::StartRefused(refusal) => match refusal.tone() {
                Tone::Error => design::outcome::Severity::CannotRead,
                _ => design::outcome::Severity::NeedsFixing,
            },
        }
    }
    #[allow(
        clippy::disallowed_methods,
        reason = "the faults carry the system’s and the run’s words"
    )]
    fn cause(&self) -> design::outcome::Sentence {
        match self {
            Self::Failed(words) => design::outcome::Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("The act did not work.")),
            Self::RunFolder(fault) => design::outcome::Sentence::outside(fault.message().as_str())
                .unwrap_or(crate::sentence!("Splat cannot list the run folder.")),
            Self::SeparationFailed(words) => design::outcome::Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("The note was not changed.")),
            Self::FileWarning(words) => design::outcome::Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("The group’s file has a problem.")),
            Self::RunsLeft(words) => outcome_words(words),
            Self::FileFlag(words, _) => design::outcome::Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("The encounter’s file has a problem.")),
            Self::Invalid(words) => design::outcome::Sentence::outside(words.as_str())
                .unwrap_or(crate::sentence!("Save cannot write this draft yet.")),
            Self::PreviousCampaignDraft => {
                crate::sentence!("Save or discard the previous campaign’s encounter first.")
            }
            Self::StartRefused(refusal) => refusal.words(),
        }
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "a kept result’s words are made by the app as a string"
)]
fn outcome_words(words: &str) -> design::outcome::Sentence {
    design::outcome::Sentence::outside(words).unwrap_or(crate::sentence!("Done."))
}

struct RefusedStart {
    owner: Uuid,
    check: Invalid,
    answer: design::results::Refusal,
    press: Uuid,
}

impl RefusedStart {
    fn replacement(&self) -> Option<&str> {
        match self.check.rows.as_ref()? {
            RowCause::Deleted { first_key, .. } => Some(first_key),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterPress {
    Undo,
    UndoRemoval,
    UndoDeletedRun,
    UndoEditor,
    ChooseFolder,
    ReplaceMissing(Uuid),
    EditHouseRule,
    UndoMember,
    UndoSeparation,
    UndoPackageChoice,
    MoveRuns(design::memo::Revision),
    SaveWithoutMoving(design::memo::Revision),
    KeepMine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberOwner {
    row: Uuid,
    root: std::path::PathBuf,
    draft: Uuid,
}

design::results::result_scope!(MemberOwner, root: std::path::Path);

struct MemberMark {
    owner: MemberOwner,
    draft: results_key::KeyWatch,
    undo: groups::MemberUndo,
}

fn removed_places(
    results: &design::Results<MemberOwner, MemberMark>,
    root: &std::path::Path,
    draft: Uuid,
) -> Vec<usize> {
    let mut places: Vec<_> = results
        .newest_first(root)
        .filter_map(|shown| {
            let mark = shown.value();
            match &mark.undo {
                groups::MemberUndo::Removed { index, .. } if mark.owner.draft == draft => {
                    Some(*index)
                }
                _ => None,
            }
        })
        .collect();
    places.sort_unstable();
    places
}

impl MemberMark {
    fn outcome(
        &self,
        place: Option<String>,
        group: &str,
    ) -> design::outcome::KeptOutcome<FooterPress> {
        design::outcome::Said::new(outcome_words(&self.undo.words(group)))
            .undo(self.undo.step(place).pressed_as(FooterPress::UndoMember))
            .into()
    }
}

impl design::results::Kept for MemberMark {
    type Owner = MemberOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> MemberOwner {
        self.owner.clone()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RunFacts {
    listed: Option<crate::design::memo::Revision>,
    open: Option<(Uuid, bool)>,
}

#[derive(Clone, Default)]
pub struct PlanKept {
    pub fights: Arc<[PlanFight]>,
    pub groups: Arc<[Arc<crate::encounter_run::RunGroup>]>,
    pub fight_of_run: Arc<std::collections::HashMap<Uuid, usize>>,
    pub names: Arc<splat_session_records::encounters::PlanNames>,
}

pub struct InWindow(());

struct HistoryRead {
    path: std::path::PathBuf,
    summary: crate::encounter_run::FightSummary,
    rewards: splat_session_records::rewards::Rewards,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunEntry {
    Open,
    FromSession,
    Return,
}

pub struct Encounters {
    draft_editor: splat_content::recovery::Editor,
    world_texts: crate::world::texts::Texts,
    active: Option<Campaign>,
    snapshot: Option<Snapshot>,
    replacements: Option<(Uuid, String, Vec<usize>)>,
    row_focus: Option<String>,
    run_facts: Revised<RunFacts>,
    plan_fights_read: crate::design::memo::Revised<Option<Uuid>>,
    plan_kept: crate::design::memo::Memo<
        (crate::design::memo::Revision, crate::design::memo::Revision),
        PlanKept,
    >,
    plan_kept_builds: usize,
    ledger_inputs: crate::design::memo::Revised<Option<model::LedgerInputs>>,
    ledger: crate::design::memo::Memo<
        crate::design::memo::Revision,
        crate::design::memo::Revised<Arc<model::Body>>,
    >,
    ledger_clock: crate::encounter_run::WordsClock,
    ledger_search: model::LedgerSearch,
    filter_choices: Option<((Uuid, bool), Arc<splat::content::creature_filter::Choices>)>,
    ready_lines: crate::difficulty::Kept<Uuid>,
    ready_lines_seen: Option<Uuid>,
    reading: reading::Reading,
    draft: Option<Draft>,
    staged: Option<(Uuid, model::PendingChoice)>,
    search: String,
    group_finder: model::GroupFinder,
    result_sort: ResultSort,
    recent_creatures: Vec<Uuid>,
    runs_known: Option<Uuid>,
    error: Option<EditorMessage>,
    start_refused: Option<RefusedStart>,
    validation_path: Option<String>,
    refusal_watch: bool,
    plan_refusal_check: Option<(PlanRefusalKey, bool)>,
    #[cfg(any(test, feature = "test-support"))]
    pub hold_reads: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub gate_reads: bool,
    edit_epoch: u64,
    edited_last_frame: bool,
    validated: Option<(Uuid, u64)>,
    group_check: Option<((Uuid, u64), Option<groups::Refusal>)>,
    owned_group_check: Option<((Uuid, Uuid, usize, u64), OwnedGroupsFound)>,
    difficulty: Option<((Uuid, u64, Uuid), Arc<crate::difficulty::Difficulty>)>,
    #[cfg(any(test, feature = "test-support"))]
    difficulty_counts: (usize, usize),
    message: Option<String>,
    discarded: Option<Draft>,
    discarded_rules: Option<settings_drafts::RulesDraft>,
    settings: settings_drafts::SettingsDrafts,
    runs_left: Option<Preview>,
    made_rule: Option<crate::encounter_settings::MadeRule>,
    rules_saved: Option<(Uuid, crate::encounter_settings::Rules)>,
    pub saved: bool,
    run: Option<crate::encounter_run::Run>,
    save_refused: bool,
    history_read: crate::design::memo::Revised<Option<HistoryRead>>,
    history_reveal: bool,
    history_blocked: Option<&'static str>,
    continue_key: Option<(u64, Option<uuid::Uuid>, Option<uuid::Uuid>, bool)>,
    pub go_to_run: Option<RunEntry>,
    pub peek: Option<Uuid>,
    focus_name: bool,
    focus_search: bool,
    editor_pane: EditorPane,
    expanded: Option<String>,
    group_draft: Option<GroupDraft>,
    discarded_group: Option<GroupDraft>,
    creature: Option<CreatureEditor>,
    discarded_creature: Option<CreatureEditor>,

    pub from_session: Option<Uuid>,
    plan_on_save: bool,
    pub saved_for_plan: Option<Result<String, String>>,
    pub renamed_group: Option<(String, String)>,
    group_in_plan: bool,
    pub wants_session: Option<Uuid>,
    pub wants_run_folder: bool,
    run_folder_focus: bool,
    pub carry: Option<crate::encounter_run::Carry>,
    pub deleted_run: RunDeletions,
    removed: std::collections::BTreeMap<Removal, groups::RemovedNote>,
    duplicated: std::collections::BTreeMap<Removal, Duplicated>,
    kept_ready: BTreeMap<Removal, KeptReady>,
    made_creatures: std::collections::BTreeMap<Removal, Duplicated>,
    removals: design::Results<KeptOwner, KeptMark>,
    removal_index: design::results::FooterIndex<(std::path::PathBuf, RemovalView)>,
    separation_names: splat_content_ui::file_act::SeparationIndex<std::path::PathBuf>,
    kept_seen: Option<(design::memo::Revision, [bool; 9], std::path::PathBuf)>,
    kept: design::Results<KeptOwner, KeptMark>,
    package_choices: design::Results<forms::ChoiceOwner, forms::Chosen>,
    separations: design::Results<
        SeparationOwner<std::path::PathBuf>,
        Separation<std::path::PathBuf, SeparatedNote>,
    >,
    separation_error: Option<SeparationFailure>,
    dead_keys_seen: u64,
    member_results: design::Results<MemberOwner, MemberMark>,
    editor_results: design::Results<EditorOwner, EditorMark>,
    search_ranked: Option<SearchRanked>,
}
pub use splat_session_records::encounters::PlanFight;
pub struct Story<'a> {
    pub events: crate::timeline::RunEvents<'a>,
    pub sessions: &'a dyn Fn() -> Vec<crate::timeline::SessionLink>,
    pub planned: &'a splat_session_records::encounters::PlannedIn,
    pub revision: Option<(
        crate::design::memo::Revision,
        u64,
        crate::design::memo::Revision,
    )>,
}
#[derive(Clone, Debug)]
pub enum ListAction {
    Resume(RunTarget),
    ReadHistory(std::path::PathBuf),
    ContinueFight(RunTarget),
    BackToRun,
    Delete(RunTarget),
    Edit(String),
    KeepReady(Uuid),
    Run(String),
    OpenGroup(String),
    RemoveGroup(groups::Shown),
    RemoveEncounter(groups::Shown),
    Duplicate(groups::Shown),
}
#[derive(Clone, Copy, Default, PartialEq)]
enum EditorPane {
    #[default]
    Roster,
    Add,
}
const START_FIGHT: &str = "Start fight";
pub const RESUME_FIGHT: &str = "Resume fight";
pub const START_ANOTHER_FIGHT: &str = "Start another fight";
pub const BACK_TO_FIGHT: &str = "Back to fight";

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static KEY_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub const BLOCKED_BY_RUN: &str = "Pause or close the open fight first.";

pub const REST_BLOCKED_BY_RUN: &str = "Close the open fight before a rest.";
const CLOSES_ENDED_RUN: &str =
    "Close the ended fight (History keeps it), save this encounter and start a fight.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFight {
    None,
    Ended,
    Going,
}
const BLOCKED_BY_DRAFT: &str = design::Unsaved::Encounter.reason();
pub const ENCOUNTER_DRAFT: &str = "Encounter draft";
pub const GROUP_DRAFT: &str = "Group draft";
pub const CREATURE_DRAFT: &str = "Creature draft";
pub const RUN_SETTINGS_DRAFT: &str = "Run settings draft";
const BLOCKED_BY_CREATURE: &str = design::Unsaved::Creature.reason();
type PlanRefusalKey = (Option<Uuid>, Uuid);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static PLAN_BLOCK_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanOpen {
    Opened,
    Refused(&'static str),
    Failed,
}

impl design::DraftOwner for Encounters {
    fn unsaved(&self, draft: design::Unsaved) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        PLAN_BLOCK_CHECKS.with(|checks| checks.set(checks.get() + 1));
        match draft {
            design::Unsaved::Group => self.group_draft.as_ref().is_some_and(|g| {
                g.dirty()
                    || self
                        .staged
                        .is_some_and(|(owner, _)| owner == g.results_key())
            }),
            design::Unsaved::Encounter => self.draft.as_ref().is_some_and(|d| {
                d.dirty()
                    || self
                        .staged
                        .is_some_and(|(owner, _)| owner == d.results_key.id())
            }),
            design::Unsaved::Creature => self.creature_dirty(),
        }
    }
}

#[cfg(test)]
impl Default for Encounters {
    fn default() -> Self {
        Self::with_world_notes(&Default::default())
    }
}

impl Encounters {
    pub fn with_world_notes(notes: &crate::world::texts::WorldNotes) -> Self {
        Self {
            draft_editor: Default::default(),
            world_texts: notes.texts().clone(),
            active: None,
            snapshot: None,
            replacements: None,
            row_focus: None,
            run_facts: Default::default(),
            plan_fights_read: Default::default(),
            plan_kept: Default::default(),
            plan_kept_builds: 0,
            ledger_inputs: Default::default(),
            ledger: Default::default(),
            ledger_clock: Default::default(),
            ledger_search: Default::default(),
            filter_choices: None,
            ready_lines: Default::default(),
            ready_lines_seen: None,
            reading: Default::default(),
            draft: None,
            staged: None,
            search: String::new(),
            group_finder: Default::default(),
            result_sort: Default::default(),
            recent_creatures: Vec::new(),
            runs_known: None,
            error: None,
            start_refused: None,
            validation_path: None,
            refusal_watch: false,
            plan_refusal_check: None,
            #[cfg(any(test, feature = "test-support"))]
            hold_reads: false,
            #[cfg(any(test, feature = "test-support"))]
            gate_reads: false,
            edit_epoch: 0,
            edited_last_frame: false,
            validated: None,
            group_check: None,
            owned_group_check: None,
            difficulty: None,
            #[cfg(any(test, feature = "test-support"))]
            difficulty_counts: Default::default(),
            message: None,
            discarded: None,
            discarded_rules: None,
            settings: Default::default(),
            runs_left: None,
            made_rule: None,
            rules_saved: None,
            saved: false,
            run: None,
            save_refused: false,
            history_read: Default::default(),
            history_reveal: false,
            history_blocked: None,
            continue_key: None,
            go_to_run: None,
            peek: None,
            focus_name: false,
            focus_search: false,
            editor_pane: Default::default(),
            expanded: None,
            group_draft: None,
            discarded_group: None,
            creature: None,
            discarded_creature: None,
            from_session: None,
            plan_on_save: false,
            saved_for_plan: None,
            renamed_group: None,
            group_in_plan: false,
            wants_session: None,
            wants_run_folder: false,
            run_folder_focus: false,
            carry: None,
            deleted_run: RunDeletions::default(),
            removed: BTreeMap::new(),
            duplicated: BTreeMap::new(),
            kept_ready: BTreeMap::new(),
            made_creatures: BTreeMap::new(),
            removals: Default::default(),
            removal_index: Default::default(),
            separation_names: Default::default(),
            kept_seen: None,
            kept: Default::default(),
            separations: Default::default(),
            package_choices: Default::default(),
            separation_error: None,
            dead_keys_seen: 0,
            member_results: Default::default(),
            editor_results: Default::default(),
            search_ranked: None,
        }
    }

    #[cfg(feature = "test-support")]
    pub fn world_texts(&self) -> &crate::world::texts::Texts {
        &self.world_texts
    }

    pub fn refocus_draft(&mut self) {
        self.focus_name = true;
    }
    fn refresh_validation_error(&mut self, edited: bool) {
        let edited_before = std::mem::replace(&mut self.edited_last_frame, edited);
        if edited || edited_before {
            self.edit_epoch += 1;
        }
        let path = self.draft.as_ref().map(|draft| draft.path.as_str());
        if path != self.validation_path.as_deref() {
            if let Some(EditorMessage::Refused(invalid)) = &mut self.error {
                self.error = Some(EditorMessage::Failed(std::mem::take(&mut invalid.text)));
            }
            self.refusal_watch = false;
            self.validated = None;
            return;
        }
        if !self.refusal_watch || matches!(self.error, Some(EditorMessage::Failed(_))) {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let key = (snapshot.revision, self.edit_epoch);
        if self.validated == Some(key) {
            return;
        }
        self.validated = Some(key);
        self.error = self.draft_refusal().map(EditorMessage::Refused);
    }
    fn draft_refusal(&self) -> Option<Invalid> {
        self.draft.as_ref()?.validate(self.snapshot.as_ref()?).err()
    }
    fn check_open_draft(&mut self) -> Option<Invalid> {
        self.watch_refusals(self.draft.as_ref()?.path.clone());
        self.draft_refusal()
    }
    fn watch_refusals(&mut self, path: String) {
        self.validation_path = Some(path);
        self.validated = None;
    }
    fn fail(&mut self, words: impl Into<String>) {
        self.error = Some(EditorMessage::Failed(words.into()));
    }
    pub(crate) fn error_text(&self) -> Option<&str> {
        self.error.as_ref().map(EditorMessage::text)
    }
    fn refused(&mut self, invalid: Invalid) {
        self.refusal_watch = true;
        self.start_refused = None;
        self.error = Some(EditorMessage::Refused(invalid));
    }
    fn act_failed(&mut self, words: String) {
        self.start_refused = None;
        self.fail(words);
    }
    fn current_start_refusal(&self) -> Option<&RefusedStart> {
        let shown = self.start_refused.as_ref()?;
        let active = matches!(&self.error, Some(EditorMessage::Refused(invalid)) if *invalid == shown.check)
            && self
                .draft
                .as_ref()
                .is_some_and(|open| open.results_key.id() == shown.owner && !open.dirty());
        active.then_some(shown)
    }

    pub fn replacement_key(&self, press: Uuid) -> Option<String> {
        let shown = self
            .current_start_refusal()
            .filter(|shown| shown.press == press)?;
        shown.replacement().map(str::to_owned)
    }

    fn start_refused(&mut self, invalid: Invalid) {
        let answer = self.draft.as_ref().and_then(|draft| {
            Some(RefusedStart {
                owner: draft.results_key.id(),
                check: invalid.clone(),
                answer: invalid.start_refusal(&draft.name)?,
                press: Uuid::new_v4(),
            })
        });
        self.refused(invalid);
        self.start_refused = answer;
    }
    fn owned_groups_diagnosis(&mut self) -> OwnedGroupsFound {
        let (Some(snapshot), Some(draft)) = (self.snapshot.as_ref(), self.draft.as_ref()) else {
            return OwnedGroupsFound {
                found: design::save_row::Diagnosis::valid(),
                origin: None,
                footer: None,
                cause: None,
            };
        };
        #[cfg(any(test, feature = "test-support"))]
        OWNED_GROUP_WORK.with(|work| work.set((work.get().0 + 1, work.get().1)));
        let key = owned_groups_key(snapshot, draft);
        if let Some((cached, found)) = &self.owned_group_check
            && *cached == key
        {
            return found.clone();
        }
        #[cfg(any(test, feature = "test-support"))]
        OWNED_GROUP_WORK.with(|work| work.set((work.get().0, work.get().1 + draft.groups.len())));
        let found = owned_groups_found(&draft.groups, snapshot, draft.id);
        self.owned_group_check = Some((key, found.clone()));
        found
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.reading.busy()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) {
        self.reading.wait();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sync_conflict(&mut self, name: &str) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_sync_conflict(name);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_encounter_rename(&mut self, from: &str, to: &str) {
        let snapshot = self.snapshot.as_mut().expect("a read of the encounters");
        let (path, id) = snapshot
            .templates
            .iter()
            .find(|template| template.name == from)
            .map(|template| (template.path.clone(), template.id))
            .expect("an encounter of that name");
        snapshot.templates.put(Template {
            path,
            id,
            name: to.to_owned(),
            summary: None,
            difficulty: Default::default(),
            repeatable: false,
            seen: None,
        });
        snapshot.revision = Uuid::new_v4();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_run_creatures(&mut self, names: impl Iterator<Item = String>) {
        let snapshot = self.snapshot.as_mut().expect("a read of the encounters");
        let mut rows = snapshot.run_creatures().rows().to_vec();
        let wolf = rows.iter().find(|row| row.lower == "wolf").unwrap().clone();
        rows.extend(names.enumerate().map(|(n, name)| {
            let mut entry = (*wolf.entry).clone();
            entry.id = Uuid::from_u128(n as u128 + 1);
            entry.name = name;
            Arc::new(crate::encounter_run::RunCreature {
                lower: entry.name.to_lowercase(),
                entry: Arc::new(entry),
                npc_stat: None,
                source: None,
                detail: wolf.detail.clone(),
                hp_missing: false,
            })
        }));
        snapshot.run_creatures = OnceLock::from(Arc::new(RunCreatures::new(rows)));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_scale(&mut self, encounters: usize, runs: usize) -> Vec<Uuid> {
        let snapshot = self.snapshot.as_mut().expect("a read of the encounters");
        let mut templates = std::mem::take(&mut snapshot.templates).into_rows();
        let mut groups: Vec<_> = snapshot.groups.shared().iter().cloned().collect();
        let mut rows: Vec<_> = snapshot.runs.iter().cloned().collect();
        let made = groups
            .iter()
            .filter(|group| group.path.starts_with("Scale group "))
            .count();
        let ran = rows
            .iter()
            .filter(|run| run.path.to_string_lossy().starts_with("scale-"))
            .count();
        let mut ids = Vec::new();
        for n in made..made + encounters {
            let (id, name) = (Uuid::new_v4(), format!("Scale fight {n}"));
            let group = crate::encounter_run::RunGroup::empty(
                Uuid::new_v4(),
                format!("Scale group {n}.md"),
                format!("Scale group {n}"),
            );
            groups.push(Arc::new(crate::encounter_run::RunGroup {
                encounter: Some(id),
                encounter_name: Some(name.clone()),
                ..group
            }));
            templates.push(Template {
                path: format!("{name}.md"),
                id,
                name,
                summary: None,
                difficulty: Default::default(),
                repeatable: false,
                seen: None,
            });
        }
        let now = crate::hermetic::now();
        for n in 0..runs {
            let template = &templates[templates.len() - 1 - n % encounters.max(1)];
            let id = Uuid::new_v4();
            ids.push(id);
            rows.push(crate::encounter_run::SavedRunInfo {
                id: Some(id),
                source: template.id,
                round: 2,
                label: "Round 2".into(),
                saved_at: Some(now.saturating_sub(n as u64 * 60)),
                ..crate::encounter_run::SavedRunInfo::fixture(
                    format!("scale-{}.json", ran + n),
                    template.name.clone(),
                    if n % 2 == 0 {
                        crate::encounter_run::Standing::Ended
                    } else {
                        crate::encounter_run::Standing::Unfinished
                    },
                )
            });
        }
        snapshot.templates = Templates::new(templates);
        snapshot.groups = groups::GroupList::new(groups, &snapshot.catalogue);
        snapshot.revision = Uuid::new_v4();
        let unread = snapshot.unread_files.clone();
        snapshot.take_run_list(
            Ok(crate::encounter_run::RunFolder {
                runs: runs::Rows::new(rows),
                unread,
            }),
            false,
        );
        ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_ended_run(&mut self, name: &str, ended: bool) {
        const PATH: &str = "simulated.json";
        let snapshot = self.snapshot.as_mut().expect("a read of the encounters");
        let source = snapshot
            .templates
            .iter()
            .find(|template| template.name == name)
            .map(|template| template.id);
        let mut rows: Vec<_> = snapshot
            .runs
            .iter()
            .filter(|row| row.path != std::path::Path::new(PATH))
            .cloned()
            .collect();
        if ended {
            rows.push(crate::encounter_run::SavedRunInfo {
                path: PATH.into(),
                id: Some(Uuid::new_v4()),
                source: source.expect("a listed encounter"),
                encounter: name.to_owned(),
                label: "Round 2".into(),
                standing: crate::encounter_run::Standing::Ended,
                round: 2,
                outcome: String::new(),
                saved_at: Some(crate::hermetic::now()),
                unsent: Vec::new(),
                seen: None,
            });
        }
        let unread = snapshot.unread_files.clone();
        snapshot.take_run_list(
            Ok(crate::encounter_run::RunFolder {
                runs: runs::Rows::new(rows),
                unread,
            }),
            false,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_connection(&mut self) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_connection();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sync_state(&mut self, name: &str, state: crate::combat_sync::SyncState) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_sync_state(name, state);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_untimed(&mut self) -> Vec<Vec<crate::encounter_run::Condition>> {
        self.run.as_mut().expect("an open run").simulate_untimed()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_conditions(&mut self, conditions: Vec<Vec<crate::encounter_run::Condition>>) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_conditions(conditions);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_rename(&mut self, name: &str, to: &str) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_rename(name, to);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_read(&mut self, name: &str, more_damage: i64) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_read(name, more_damage);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_run_error(&mut self, message: &str) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_error(message);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sheet_update(&mut self, name: &str) {
        self.run
            .as_mut()
            .expect("an open run")
            .note_sheet_update(&[name.to_owned()]);
    }

    pub fn has_run(&self) -> bool {
        self.run.is_some()
    }
    pub(crate) fn open_fight(&self) -> OpenFight {
        match &self.run {
            None => OpenFight::None,
            Some(run) if run.ended() && run.closes_without_asking() => OpenFight::Ended,
            Some(_) => OpenFight::Going,
        }
    }
    fn close_ended_run(&mut self, active: &Campaign) -> Result<(), String> {
        match self.open_fight() {
            OpenFight::None => Ok(()),
            OpenFight::Going => Err(BLOCKED_BY_RUN.to_owned()),
            OpenFight::Ended => {
                let run = self.run.as_mut().expect("an open run");
                run.try_close_run()?;
                self.close_shown_run(active, false);
                Ok(())
            }
        }
    }
    pub fn run_mut(&mut self) -> Option<&mut crate::encounter_run::Run> {
        self.run.as_mut()
    }
    pub fn run(&self) -> Option<&crate::encounter_run::Run> {
        self.run.as_ref()
    }
    pub fn run_copy_label(&self) -> Option<String> {
        let number = self.run()?.recovery.copy_number;
        (number > 0 && self.runs_now().open_has_twin()).then(|| format!("Copy {number}"))
    }
    pub fn settings_unsaved(&self) -> bool {
        !self.settings.rules.is_empty()
    }
    pub fn folder_unsaved(&self, kind: CombatFolder) -> bool {
        !self.settings.folder(kind).draft.is_empty()
    }
    pub fn edited_folder(&self) -> Option<CombatFolder> {
        CombatFolder::ALL
            .into_iter()
            .find(|&kind| self.folder_unsaved(kind))
    }
    pub(crate) fn settings_draft_waits(&self) -> Option<&'static str> {
        if self.settings_unsaved() {
            Some("Save or discard the changes in Campaign, Rules and runs first.")
        } else if self.edited_folder().is_some() {
            Some("Save or discard the folder changes in Campaign, Link and folder first.")
        } else {
            None
        }
    }
    pub fn run_not_saved(&self) -> Option<String> {
        self.run
            .as_ref()
            .filter(|run| run.needs_save())
            .map(|run| run.strip().name)
    }
    pub fn unsaved(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(crate::encounter_run::Run::needs_save)
            || self.draft_dirty()
            || self.has_staged()
            || self.settings_unsaved()
            || self.edited_folder().is_some()
    }
    pub fn dirty(&self) -> bool {
        self.has_run() || self.unsaved()
    }
    fn draft_difficulty(&mut self) -> Option<Arc<crate::difficulty::Difficulty>> {
        let (snapshot, draft) = (self.snapshot.as_ref()?, self.draft.as_ref()?);
        let key = (snapshot.revision, self.edit_epoch, draft.id);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.difficulty_counts.0 += 1;
        }
        if self.difficulty.as_ref().map(|(at, _)| *at) != Some(key) {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.difficulty_counts.1 += 1;
            }
            let difficulty = roster_difficulty(
                &draft.setup,
                &snapshot.catalogue,
                &snapshot.known_creature_names,
                &snapshot.scale,
                None,
            );
            self.difficulty = Some((key, Arc::new(difficulty)));
        }
        self.difficulty
            .as_ref()
            .map(|(_, difficulty)| Arc::clone(difficulty))
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn difficulty_counts(&self) -> (usize, usize) {
        self.difficulty_counts
    }
    pub fn builder_open(&self) -> bool {
        self.draft.is_some() || self.group_draft.is_some()
    }
    pub fn editor_open(&self) -> bool {
        self.group_draft.is_none() && self.draft.is_some()
    }
    pub fn draft_name(&self) -> Option<String> {
        self.draft
            .as_ref()
            .map(|d| d.name.clone())
            .or_else(|| self.group_draft.as_ref().map(GroupDraft::name))
    }
    pub fn saved_files(&self) -> &SavedRuns {
        self.snapshot
            .as_ref()
            .map_or(SavedRuns::none(), |snapshot| &snapshot.runs)
    }

    fn checked_run(
        &self,
        target: &RunTarget,
        active: &Campaign,
    ) -> Result<&crate::encounter_run::SavedRunInfo, String> {
        target.verify(
            self.saved_files(),
            self.run_directory(active).as_deref(),
            active.id,
        )
    }

    pub fn saved_runs(&self) -> splat_session_records::saved_runs::SavedRuns {
        self.runs_now()
    }

    pub fn saved_party(&self, run: Uuid) -> Option<&BTreeMap<Uuid, (i64, i64)>> {
        self.snapshot.as_ref()?.runs.party(run)
    }

    pub fn plan_revision(&self) -> Option<Uuid> {
        self.snapshot.as_ref().map(|snapshot| snapshot.revision)
    }
    pub fn plan_fights_revision(&mut self) -> crate::design::memo::Revision {
        self.plan_fights_read
            .set(self.snapshot.as_ref().map(|snapshot| snapshot.revision));
        self.plan_fights_read.revision()
    }

    pub fn plan_kept(&mut self) -> PlanKept {
        let revision = (self.plan_fights_revision(), self.saved_runs_revision());
        if let Some(kept) = self.plan_kept.get(revision) {
            return kept.clone();
        }
        self.plan_kept_builds += 1;
        let fights = self.plan_fights();
        let fight_of_run = splat_session_records::encounters::fight_of_run(&fights);
        let groups = self.plan_groups();
        let names = splat_session_records::encounters::PlanNames::new(
            fights
                .iter()
                .map(|fight| (fight.name.as_str(), fight.path.as_str(), fight.id)),
            groups
                .iter()
                .map(|group| (group.name.as_str(), group.path.as_str(), group.id)),
        );
        let built = PlanKept {
            fights: fights.into(),
            groups: groups.into(),
            fight_of_run: fight_of_run.into(),
            names: names.into(),
        };
        self.plan_kept.get_or(revision, || built).clone()
    }

    pub fn plan_fights(&self) -> Vec<PlanFight> {
        let runs = self.runs_now();
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .templates
                .iter()
                .map(|template| PlanFight {
                    saved: runs.unfinished_of(template.id).cloned(),
                    id: template.id,
                    name: template.name.clone(),
                    path: template.path.clone(),
                    summary: template
                        .summary
                        .as_ref()
                        .map(|roster| roster.parts.clone())
                        .unwrap_or_default(),
                    revision: template.summary.as_ref().map(|roster| roster.revision),
                    difficulty: template.difficulty.clone(),
                })
                .chain(snapshot.catalogue.claimed(&["encounter"]).map(|duplicate| {
                    PlanFight::unprepared(
                        duplicate.entry.id,
                        duplicate.entry.name.clone(),
                        duplicate.entry.path.clone(),
                    )
                }))
                .collect()
        })
    }
    pub fn run_directory(&self, active: &Campaign) -> Option<std::path::PathBuf> {
        self.snapshot.as_ref()?.runs_directory(active).ok()
    }
    pub fn plan_blocked(&self) -> Option<&'static str> {
        self.start_blocked().or(self
            .reading
            .busy()
            .then_some("Still reading this campaign."))
    }
    pub fn take_refusal(&mut self) -> Option<String> {
        self.error.take().map(EditorMessage::into_text)
    }
    pub(super) fn open_run_is(&self, row: &crate::encounter_run::SavedRunInfo) -> bool {
        self.run
            .as_ref()
            .and_then(crate::encounter_run::Run::live_info)
            .is_some_and(|open| open.covers(row))
    }
    pub fn open_saved_run(&mut self, path: &std::path::Path, active: &Campaign) {
        match splat_campaign::encounter_run::read_saved(path, active.id) {
            Ok(saved)
                if matches!(
                    saved.state.phase,
                    splat_campaign::encounter_run::Phase::Ended { .. }
                ) =>
            {
                self.set_history_read(Some(HistoryRead {
                    path: path.to_path_buf(),
                    summary: splat_campaign::encounter_run::saved_summary(&saved),
                    rewards: splat_session_records::rewards::Rewards::from_saved(&saved),
                }));
                self.history_reveal = true;
                self.error = None;
            }
            Ok(_) => match crate::encounter_run::Run::open(path, active.id)
                .and_then(|run| self.close_ended_run(active).map(|()| run))
            {
                Ok(mut run) => {
                    run.guard_campaign(&active.path);
                    if let Some(carry) = &self.carry {
                        run.rest_saved_setup(carry.rest_order);
                    }
                    self.install_run(run);
                    self.go_to_run = Some(RunEntry::Open);
                    self.error = None;
                }
                Err(error) => self.fail(error),
            },
            Err(error) => self.fail(error),
        }
    }
    pub fn continue_saved_run(&mut self, path: &std::path::Path, active: &Campaign) {
        let open_here = self
            .run
            .as_ref()
            .is_some_and(|run| run.path() == Some(path));
        if !open_here {
            if self.has_run() {
                self.fail(BLOCKED_BY_RUN.to_owned());
                return;
            }
            match crate::encounter_run::Run::open(path, active.id) {
                Ok(mut run) => {
                    run.guard_campaign(&active.path);
                    self.install_run(run);
                }
                Err(error) => {
                    self.fail(error);
                    return;
                }
            }
        }
        if let Some(run) = &mut self.run
            && run.ended()
        {
            run.page.request_unend();
        }
        self.set_history_read(None);
        self.go_to_run = Some(if open_here {
            RunEntry::Return
        } else {
            RunEntry::Open
        });
        self.error = None;
    }
    pub fn follow_continue_rule(&mut self, timeline: &crate::timeline::Book) {
        let ended = self
            .run
            .as_ref()
            .filter(|run| run.ended())
            .map(|run| run.id());
        let read = self
            .history_read
            .as_ref()
            .and_then(|read| self.runs_now().at(&read.path)?.id);
        let unsettled = timeline.conflict();
        let key = (timeline.changes(), ended, read, unsettled);
        if self.continue_key == Some(key) {
            if let Some(run) = self.run.as_mut() {
                run.answer_still_stands();
            }
            return;
        }
        let rule = |id| continue_rule(timeline, id);
        if let Some(run) = self.run.as_mut().filter(|run| run.ended()) {
            run.continue_blocked = rule(run.id());
            run.answer_still_stands();
        }
        self.history_blocked = read.and_then(rule);
        self.continue_key = Some(key);
    }
    pub fn paused_run(&self) -> Option<&crate::encounter_run::SavedRunInfo> {
        if self.has_run() {
            return None;
        }
        self.snapshot.as_ref()?.runs.paused()
    }
    pub fn paused_run_count(&self) -> usize {
        self.runs_now().unfinished_count()
    }
    pub fn run_takes_arrivals(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(crate::encounter_run::Run::takes_arrivals)
    }
    pub fn show_arrivals(&mut self, group: Uuid) {
        if let Some(run) = &mut self.run {
            run.show_arrivals();
            run.arrival_offer.requested = Some(group);
        }
    }
    fn held_reason(&self, draft: design::Unsaved) -> (&'static str, &'static str) {
        if let Some(choice) = self.staged_choice()
            && !self.encounter_dirty()
        {
            (choice.reason(), choice.reason())
        } else {
            (draft.reason(), draft.short_reason())
        }
    }

    fn replacement_held(&mut self) -> Option<&'static str> {
        let reason = self.held_reason(design::first_unsaved(self)?).0;
        self.fail(reason.to_owned());
        Some(reason)
    }
    pub fn new_group_in_plan(&mut self) -> PlanOpen {
        if let Some(reason) = self.replacement_held() {
            return PlanOpen::Refused(reason);
        }
        self.begin_group("");
        self.group_in_plan = true;
        PlanOpen::Opened
    }

    pub fn new_group_from_run(&mut self, name: &str) {
        if self.replacement_held().is_none() {
            self.begin_group(name);
        }
    }

    fn begin_group(&mut self, name: &str) {
        self.clear_notice();
        self.new_named_group(name);
        self.discarded_group = None;
        self.editor_pane = EditorPane::Add;
    }
    pub fn open_group_in_plan(&mut self, path: &str, active: &Campaign) -> PlanOpen {
        if let Some(reason) = self.replacement_held() {
            return PlanOpen::Refused(reason);
        }
        self.clear_notice();
        match GroupDraft::open(&active.path, path, self.snapshot.as_ref()) {
            Ok(draft) => {
                if self
                    .group_draft
                    .as_ref()
                    .is_none_or(|open| open.path() != draft.path())
                {
                    self.search.clear();
                }
                self.group_draft = Some(draft);
                self.discarded_group = None;
                self.group_in_plan = true;
                self.editor_pane = EditorPane::Roster;
                self.expanded = None;
                self.error = None;
                self.message = None;
                PlanOpen::Opened
            }
            Err(error) => {
                self.fail(error);
                PlanOpen::Failed
            }
        }
    }
    pub fn group_open_in_plan(&self) -> bool {
        self.group_in_plan && self.group_draft.is_some()
    }
    pub fn group_discarded_in_plan(&self) -> bool {
        self.group_in_plan && self.group_draft.is_none() && self.discarded_group.is_some()
    }
    pub fn group_discard_line<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
    ) -> Option<design::outcome::KeptLine<'f, ()>> {
        if !self.group_discarded_in_plan() {
            return None;
        }
        let root = self.active.as_ref()?.path.clone();
        self.kept
            .get(&KeptOwner {
                root,
                kind: KeptResult::GroupDiscarded,
            })
            .map(|shown| {
                shown.outcome(frame, |_| {
                    let draft = self.discarded_group.as_ref();
                    discard_outcome(
                        draft.map_or_else(String::new, GroupDraft::name),
                        draft.is_some_and(GroupDraft::file_gone),
                        (),
                    )
                })
            })
    }
    pub fn undo_group_discard_in_plan(&mut self, ticket: design::results::Ticket) {
        let Some(active) = &self.active else { return };
        if !self.group_discarded_in_plan() {
            return;
        }
        let _ = self.kept.undo(&ticket, &active.path).apply(|mark| {
            if mark.0.kind != KeptResult::GroupDiscarded {
                return Err(());
            }
            self.group_draft = self.discarded_group.take();
            self.message = None;
            self.error = None;
            Ok(())
        });
    }
    pub fn plan_groups(&self) -> Vec<Arc<crate::encounter_run::RunGroup>> {
        self.snapshot
            .as_ref()
            .map_or_else(Vec::new, |snapshot| snapshot.plan_groups.clone())
    }
    pub fn plan_refusal_stands(&mut self, group: Uuid) -> bool {
        let key = (
            self.snapshot.as_ref().map(|snapshot| snapshot.revision),
            group,
        );
        if let Some((cached, stands)) = self.plan_refusal_check
            && cached == key
        {
            return stands;
        }
        let stands = self.plan_group_blocked().is_some()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.groups.iter().any(|g| g.id == group));
        self.plan_refusal_check = Some((key, stands));
        stands
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn searchable_creature(&self, name: &str) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.creatures.iter().any(|c| c.name == name))
    }
    pub fn forget_plan_refusal(&mut self) {
        self.plan_refusal_check = None;
    }
    pub fn plan_group_id(&self, path: &str) -> Option<Uuid> {
        self.snapshot
            .as_ref()?
            .groups
            .iter()
            .find(|group| group.path == path)
            .map(|group| group.id)
    }
    pub fn plan_group_blocked(&self) -> Option<&'static str> {
        #[cfg(any(test, feature = "test-support"))]
        PLAN_BLOCK_CHECKS.with(|checks| checks.set(checks.get() + 1));
        design::first_unsaved(self)
            .map(|draft| self.held_reason(draft).0)
            .or(self
                .snapshot
                .is_none()
                .then_some("Still reading this campaign."))
    }
    pub fn new_from_plan(&mut self, session: Option<Uuid>) -> PlanOpen {
        if let Some(reason) = self.replacement_held() {
            return PlanOpen::Refused(reason);
        }
        self.new_encounter();
        self.from_session = session;
        self.plan_on_save = true;
        PlanOpen::Opened
    }
    pub fn new_encounter(&mut self) {
        self.clear_notice();
        self.search.clear();
        let mut draft = Draft::new();
        if let Some(snapshot) = &self.snapshot {
            for creature in snapshot.creatures.iter().filter(|c| c.party) {
                draft.add(creature.id, true);
            }
        }
        self.draft = Some(draft);
        self.focus_name = true;
        self.error = None;
        self.message = None;
        self.from_session = None;
        self.plan_on_save = false;
        self.creature = None;
    }

    pub fn edit_from_plan(
        &mut self,
        id: Uuid,
        session: Option<Uuid>,
        active: &Campaign,
    ) -> Result<(), String> {
        if let Some(reason) = self.plan_group_blocked() {
            return Err(reason.to_owned());
        }
        let gone = || "This encounter is no longer in the campaign. Open it from Encounters.";
        let path = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .templates
                    .iter()
                    .find(|template| template.id == id)
                    .map(|template| template.path.clone())
            })
            .ok_or_else(|| gone().to_owned())?;
        if !active.path.join(&path).is_file() {
            return Err(gone().to_owned());
        }
        let draft = Draft::open(&active.path, &path)?;
        if draft.id != id {
            return Err(gone().to_owned());
        }
        self.clear_notice();
        self.search.clear();
        self.group_draft = None;
        self.group_in_plan = false;
        self.draft = Some(draft);
        self.from_session = session;
        self.plan_on_save = false;
        self.error = None;
        self.message = None;
        Ok(())
    }

    pub fn open_group_id(&self) -> Option<Uuid> {
        self.group_draft
            .as_ref()
            .filter(|group| {
                !self.group_in_plan && group.origin() == design::save_row::DraftOrigin::Saved
            })
            .map(GroupDraft::id)
    }

    pub fn group_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.groups.by_id(id)?.name)
    }

    pub fn return_to_group(&mut self, id: Uuid, active: &Campaign) -> bool {
        if self.replacement_held().is_some() {
            return false;
        }
        let Some(group) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.groups.by_id(id))
        else {
            return false;
        };
        let path = group.path.clone();
        self.open_group_file(&path, active, Some(id))
    }

    fn open_group_file(&mut self, path: &str, active: &Campaign, expected: Option<Uuid>) -> bool {
        match GroupDraft::open(&active.path, path, self.snapshot.as_ref()) {
            Ok(draft) if expected.is_none_or(|id| draft.id() == id) => {
                self.clear_notice();
                self.search.clear();
                self.draft = None;
                self.creature = None;
                self.group_in_plan = false;
                self.group_draft = Some(draft);
                self.expanded = None;
                self.error = None;
                self.message = None;
                true
            }
            Ok(_) => {
                self.fail("The group file changed. Open it from Groups.".to_owned());
                false
            }
            Err(e) => {
                self.fail(e);
                false
            }
        }
    }

    pub fn open_encounter(&self) -> Option<Uuid> {
        self.draft
            .as_ref()
            .filter(|draft| draft.baseline.is_some())
            .map(|draft| draft.id)
    }

    pub fn encounter_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.templates.first_with_id(id)?.name)
    }

    pub fn encounter_source(&self, id: Uuid) -> Option<&str> {
        let row = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        Some(design::layout::picker_folder(&row.path, &row.name).unwrap_or(&row.path))
    }

    pub fn has_encounter(&self, id: Uuid) -> bool {
        self.snapshot
            .as_ref()
            .is_none_or(|snapshot| snapshot.templates.first_with_id(id).is_some())
    }

    pub fn is_read(&self) -> bool {
        self.snapshot.is_some()
    }

    pub fn return_to(&mut self, id: Option<Uuid>, active: &Campaign) -> bool {
        if self.open_encounter() == id
            && self.group_draft.is_none()
            && (id.is_some() || self.draft.is_none())
        {
            return true;
        }
        if self.replacement_held().is_some() {
            return false;
        }
        match id {
            Some(id) => match self.edit_from_plan(id, None, active) {
                Ok(()) => true,
                Err(reason) => {
                    self.fail(reason);
                    false
                }
            },
            None => {
                if self.draft.is_some() || self.group_draft.is_some() {
                    self.clear_notice();
                    self.group_draft = None;
                    self.group_in_plan = false;
                    self.draft = None;
                    self.message = None;
                    self.error = None;
                    self.creature = None;
                    self.from_session = None;
                    self.plan_on_save = false;
                }
                true
            }
        }
    }

    pub fn end_session_route(&mut self) {
        self.from_session = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn draft_path(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.path.as_str())
    }

    pub fn run_path(&mut self, path: &str, active: &Campaign, modules: &[Module]) {
        if let Some(reason) = self.start_blocked() {
            self.fail(reason.to_owned());
            return;
        }
        self.creature = None;
        match Draft::open(&active.path, path) {
            Ok(d) => {
                self.draft = Some(d);
                self.open_run(active, modules);
                self.draft = None;
            }
            Err(e) => self.fail(e),
        }
    }
    pub fn start_fight_with(
        &mut self,
        fight: &crate::world::StartFight,
        active: &Campaign,
        modules: &[Module],
    ) {
        self.clear_notice();
        if let Some(reason) = self.plan_blocked() {
            self.fail(reason.to_owned());
            return;
        }
        self.error = None;
        self.reload_snapshot(active, modules);
        if self.error.is_some() {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut draft = Draft::new();
        for creature in snapshot.creatures.iter().filter(|creature| creature.party) {
            draft.add(creature.id, true);
        }
        if let Some(id) = fight.creature {
            let slot = draft.add(id, false);
            if fight.npc {
                slot.overrides
                    .insert("name".into(), fight.name.clone().into());
            }
        }
        let roster = |setup: &Setup| {
            let mut slots: Vec<_> = setup
                .roster
                .iter()
                .map(|slot| {
                    let text = |value: &Value| serde_yaml_ng::to_string(value).unwrap_or_default();
                    (
                        slot.creature
                            .as_ref()
                            .and_then(|reference| snapshot.catalogue.resolve_ref(reference).ok()),
                        slot.party_slot.clone(),
                        slot.side.clone(),
                        slot.count(),
                        text(&slot.controller),
                        text(&Value::Mapping(slot.initial.clone())),
                        text(&Value::Mapping(slot.overrides.clone())),
                        text(&Value::Mapping(slot.extra.clone())),
                    )
                })
                .collect();
            slots.sort();
            let mut rest = setup.clone();
            rest.roster.clear();
            (slots, serde_yaml_ng::to_string(&rest).unwrap_or_default())
        };
        let wanted = roster(&draft.setup);
        let base = format!("Fight with {}", fight.name);
        let mut existing = None;
        let mut taken = std::collections::HashMap::new();
        for template in snapshot.templates.iter() {
            taken
                .entry(template.name.to_ascii_lowercase())
                .or_insert(template);
        }
        let runs = self.runs_now();
        for number in 1.. {
            let name = if number == 1 {
                base.clone()
            } else {
                format!("{base} {number}")
            };
            let Some(template) = taken.get(&name.to_ascii_lowercase()) else {
                draft.name = name;
                break;
            };
            let run = runs.any_of(template.id);
            if !run
                && Draft::open(&active.path, &template.path)
                    .is_ok_and(|other| roster(&other.setup) == wanted)
            {
                existing = Some(template.path.clone());
                break;
            }
        }
        if let Some(path) = existing {
            self.run_path(&path, active, modules);
        } else {
            if let Err(error) = draft.save_with(active, modules, self.snapshot.as_ref()) {
                self.fail(error.into_text());
                return;
            }
            self.draft = Some(draft);
            self.open_run(active, modules);
            self.draft = None;
            self.reload_snapshot(active, modules);
            self.saved = true;
        }
        if fight.creature.is_none()
            && let Some(run) = self.run.as_mut()
        {
            run.made_up(&fight.name);
        }
    }
    pub fn library_destination(&self) -> Option<(Uuid, String)> {
        if let Some(group) = self.group_draft.as_ref() {
            return Some((group.results_key(), group.name()));
        }
        let draft = self.draft.as_ref()?;
        if let Some(group) = draft
            .groups
            .iter()
            .find(|g| Some(g.path()) == draft.add_to.as_deref())
        {
            return Some((group.results_key(), group.name()));
        }
        Some((draft.results_key.id(), draft.name.clone()))
    }

    pub fn add_copy_to_draft(
        &mut self,
        id: Uuid,
        name: &str,
    ) -> Option<design::outcome::plain::PlainLine<FooterPress>> {
        let (key, group) = self.library_destination()?;
        if let Some(draft) = self.group_draft.as_mut() {
            draft.add_result(id, name, None, AddAs::More(None));
        } else {
            self.draft
                .as_mut()?
                .add_participant(id, name, false, None, AddAs::More(None));
        }
        self.refresh_validation_error(true);
        let frame = design::outcome::PaneFrame::new();
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.results_key.id() == key)
        {
            self.record_editor_results();
            let shown = self
                .editor_results
                .newest_first(&self.active.as_ref()?.path)
                .find(|shown| shown.value().owner.draft == key)?;
            Some(
                shown
                    .outcome(&frame, |mark| mark.undo.outcome(None))
                    .into_plain(),
            )
        } else {
            self.record_member_results();
            let shown = self
                .member_results
                .newest_first(&self.active.as_ref()?.path)
                .find(|shown| shown.value().owner.draft == key)?;
            Some(
                shown
                    .outcome(&frame, |mark| mark.outcome(None, &group))
                    .into_plain(),
            )
        }
    }

    pub fn draft_uses_creature(&self, id: Uuid) -> bool {
        let catalogue = self.snapshot.as_ref().map(|s| s.catalogue.as_ref());
        self.draft.as_ref().is_some_and(|draft| {
            draft
                .setup
                .roster
                .iter()
                .any(|slot| slot.creature_id(catalogue) == Some(id))
                || draft.groups.iter().any(|group| group.uses_creature(id))
        }) || self
            .group_draft
            .as_ref()
            .is_some_and(|group| group.uses_creature(id))
    }

    fn add_made_creature(&mut self, id: Uuid) {
        if let Some(draft) = self.draft.as_mut() {
            draft.add_chosen(id, false);
        } else if let Some(draft) = self.group_draft.as_mut() {
            draft.add(id);
        }
    }
    pub fn draft_word(&self) -> &'static str {
        if self.group_draft.is_some() {
            GROUP_DRAFT
        } else {
            ENCOUNTER_DRAFT
        }
    }
    pub fn draft_kind(&self) -> &'static str {
        if self.group_draft.is_some() {
            "Group"
        } else {
            "Encounter"
        }
    }
    pub fn draft_links_to(&self, target: &crate::world::creation::Target) -> bool {
        let catalogue = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.catalogue.as_ref());
        self.draft.as_ref().is_some_and(|draft| {
            draft.dirty()
                && (draft
                    .setup
                    .roster
                    .iter()
                    .any(|slot| slot.creature_id(catalogue) == Some(target.id))
                    || target.linked(&draft.path, &draft.prose())
                    || draft.groups.iter().any(|group| group.links_to(target)))
        }) || self
            .group_draft
            .as_ref()
            .is_some_and(|draft| draft.links_to(target))
    }

    pub fn draft_dirty(&self) -> bool {
        self.encounter_dirty() || self.creature_dirty()
    }
    pub fn encounter_dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Draft::dirty)
            || self.group_draft.as_ref().is_some_and(GroupDraft::dirty)
    }
    pub fn creature_dirty(&self) -> bool {
        self.creature.as_ref().is_some_and(CreatureEditor::dirty)
    }
    pub fn pending_sync_names(&self) -> Vec<String> {
        self.run
            .as_ref()
            .map_or_else(Vec::new, crate::encounter_run::Run::pending_sync_names)
    }
    pub fn pending_sync(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(crate::encounter_run::Run::pending_sync)
    }
    fn reload(&mut self, campaign: Campaign) {
        self.refresh_file_results();
        self.creature = None;
        self.set_history_read(None);

        if self.active.as_ref().is_none_or(|old| old.id != campaign.id) {
            self.recent_creatures.clear();
            self.discarded = None;
            self.discarded_group = None;
            self.discarded_rules = None;
            self.made_rule = None;
            self.rules_saved = None;
            self.settings = settings_drafts::SettingsDrafts::default();
        }
        if self
            .active
            .as_ref()
            .is_none_or(|old| old.id != campaign.id || old.path != campaign.path)
        {
            self.deleted_run = RunDeletions::default();
        }
        self.removed.clear();
        self.duplicated.clear();
        self.kept_ready.clear();
        self.made_creatures.clear();
        self.end_gone_removals();
        self.active = Some(campaign.clone());
        self.draft = None;
        self.group_draft = None;
        self.group_in_plan = false;
        self.snapshot = None;
        self.forget_ready_lines();
        self.error = None;
        self.reading.step(reading::Event::Want(reading::Kind::Load));
    }
    fn forget_ready_lines(&mut self) {
        self.ready_lines = crate::difficulty::Kept::default();
        self.ready_lines_seen = None;
    }
    fn want_refresh(&mut self) {
        self.reading
            .step(reading::Event::Want(reading::Kind::Refresh));
    }
    pub fn refresh_content(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        root: &std::path::Path,
    ) {
        if let Some(active) = campaigns.active_campaign()
            && self
                .active
                .as_ref()
                .is_some_and(|c| c.id == active.id && c.path == active.path)
        {
            let _ = (root, ctx);
            self.refresh_file_results();
            self.want_refresh();
        }
    }
    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll_reads(ctx, campaigns);
        self.note_run_facts();
    }

    pub fn saved_runs_revision(&self) -> crate::design::memo::Revision {
        self.run_facts.revision()
    }

    fn note_run_facts(&mut self) {
        let facts = RunFacts {
            listed: self
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.runs_read.revision()),
            open: self
                .run
                .as_ref()
                .map(crate::encounter_run::Run::keeps_saved_hp),
        };
        self.run_facts.set(facts);
    }

    fn install_run(&mut self, mut run: crate::encounter_run::Run) {
        run.hold_file(InWindow(()));
        if let Some(snapshot) = &self.snapshot {
            run.run_index = snapshot.run_index.clone();
        }
        self.run = Some(run);
    }
    fn poll_reads(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        #[cfg(any(test, feature = "test-support"))]
        let hold = reading::Hold {
            results: self.hold_reads,
            gate: self.gate_reads,
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let hold = reading::Hold::default();
        let held = hold.results;
        if !held
            && let Some(active) = campaigns.active_campaign()
            && match &self.active {
                None => true,
                Some(c) => (c.id != active.id || c.path != active.path) && !self.dirty(),
            }
        {
            self.reload(active);
        }
        let inputs = self
            .active
            .as_ref()
            .and_then(|page| reading::Inputs::now(campaigns, page));
        if let Some(inputs) = inputs
            && self.active.as_ref() != Some(inputs.campaign)
        {
            self.active = Some(inputs.campaign.clone());
        }
        let landed = self
            .reading
            .step(reading::Event::Poll { inputs, ctx, hold });
        if let Some(landed) = landed {
            self.land(landed);
        }
        if let Some(inputs) = inputs {
            self.follow_reads(inputs);
        }
        if !held {
            self.follow_run_folder();
        }
        while self.dead_keys_seen != results_key::dead_keys() {
            self.dead_keys_seen = results_key::dead_keys();
            self.end_dead_results();
        }
    }
    fn end_dead_results(&mut self) {
        self.editor_results
            .end_unreachable(|mark| mark.draft.alive());
        self.member_results
            .end_unreachable(|mark| mark.draft.alive());
    }
    fn save_draft(&mut self, _ctx: &StateContext, active: &Campaign, modules: &[Module]) {
        if let Some(error) = self.check_open_draft() {
            self.refused(error);
            return;
        }
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let outcome = draft.save_with(active, modules, self.snapshot.as_ref());
        draft.groups_written = false;
        match outcome {
            Ok(_) => {
                self.saved = true;
                self.error = None;
                self.message = Some("Encounter saved.".into());
                Self::record_kept(&mut self.kept, self.active.as_ref(), KeptResult::Saved);
                if let (Some(run), Ok(entry)) =
                    (self.run.as_mut(), Entry::parse(&draft.path, &draft.source))
                    && run.follow_prep(entry.id, &splat::content::list_formats::prose(&entry))
                {
                    run.autosave();
                }

                if std::mem::take(&mut self.plan_on_save) {
                    self.saved_for_plan = Some(splat_session_records::encounters::file_link(
                        &draft.path,
                        &draft.name,
                    ));
                }
                if let (Some(s), Ok(entry)) =
                    (&mut self.snapshot, Entry::parse(&draft.path, &draft.source))
                {
                    s.revision = Uuid::new_v4();
                    let difficulty = roster_difficulty(
                        &draft.setup,
                        &s.catalogue,
                        &s.known_creature_names,
                        &s.scale,
                        None,
                    );
                    let (preview, parts) = model::Preview::encounter(
                        &entry,
                        &draft.setup,
                        &s.catalogue,
                        &s.known_creature_names,
                        |id| s.creature_by_id(id).is_some_and(Creature::synced_sheet),
                    );
                    s.previews.insert(draft.path.clone(), preview);
                    s.templates.put(Template {
                        path: draft.path.clone(),
                        id: entry.id,
                        name: draft.name.clone(),
                        summary: Some(history::Roster::new(
                            parts,
                            draft.setup.roster.len(),
                            &difficulty,
                        )),
                        difficulty,
                        repeatable: draft.setup.repeatable,
                        seen: Some(crate::file_batch::Print::of(draft.source.as_bytes())),
                    });
                }
            }
            Err(ActFault::Refused { refusal, read }) => {
                let invalid = self.recheck_refusal(*read, refusal);
                self.refused(invalid);
            }
            Err(ActFault::Failed(words)) => self.act_failed(words),
        }
    }
    fn make_it_yours(&mut self, key: &str, focus: forms::CreatureField, active: &Campaign) {
        if self.creature_dirty() {
            self.fail(BLOCKED_BY_CREATURE.to_owned());
            return;
        }
        let result = (|| -> Result<CreatureEditor, String> {
            let snapshot = self
                .snapshot
                .as_ref()
                .ok_or("Still reading this campaign.")?;
            let draft = self.draft.as_ref().ok_or("No encounter is open.")?;
            let slot = draft
                .slot_index(key)
                .ok_or("This row is no longer in the encounter.")?;
            let reference = draft.setup.roster[slot]
                .creature
                .as_ref()
                .ok_or("This row has no creature.")?;
            let id = snapshot.catalogue.resolve_ref(reference)?;
            let indexed = &snapshot.catalogue.entries[&id];
            if indexed.private && indexed.owner == active.id {
                return CreatureEditor::open(&active.path, &indexed.entry.path, focus);
            }
            let text = snapshot
                .catalogue
                .text_of(id)
                .ok_or("This creature’s text is not available.")?;
            let source = crate::content_workspace::CopySource {
                entry: indexed.entry.clone(),
                text,
                root: None,
                campaign: None,
            };
            let base = format!("{} copy", indexed.entry.name);
            let name = (1usize..)
                .map(|n| {
                    if n == 1 {
                        base.clone()
                    } else {
                        format!("{base} {n}")
                    }
                })
                .find(|name| {
                    !snapshot.entry_names.contains(&name.to_lowercase())
                        && note_path(&active.path, &format!("{name}.md")).is_ok_and(|p| !p.exists())
                })
                .ok_or("Splat could not name the copy.")?;
            let plan = crate::content_workspace::CopyPlan::prepare(
                &source,
                &active.path,
                Some(active.id),
                &name,
                "",
                &snapshot.catalogue,
            )?;
            let copy_id = Entry::parse(&plan.relative, &plan.text)?.id;
            CreatureEditor::copy_of(
                CreatureCopy {
                    plan,
                    encounter: draft.id,
                    target: CopyTarget::Row(draft.setup.roster[slot].key.clone()),
                    was: reference.clone(),
                    id: copy_id,
                    from: indexed.entry.name.clone(),
                },
                focus,
            )
        })();
        match result {
            Ok(editor) => {
                self.clear_notice();
                self.open_creature_form(editor);
                self.error = None;
            }
            Err(e) => self.fail(e),
        }
    }

    fn open_creature_form(&mut self, form: CreatureEditor) {
        self.creature = Some(form);
        self.discarded_creature = None;
        self.editor_pane = EditorPane::Add;
    }

    fn take_read(&mut self, snapshot: &mut Snapshot, keep_names: bool, campaign: &Campaign) {
        if let Some(old) = &mut self.snapshot
            && old.campaign == campaign.id
            && old
                .basis
                .as_ref()
                .is_none_or(|basis| basis.campaign.path == campaign.path)
            && old.runs_directory(campaign) == snapshot.runs_directory(campaign)
        {
            std::mem::swap(&mut old.runs, &mut snapshot.runs);
            std::mem::swap(&mut old.unread_files, &mut snapshot.unread_files);
            std::mem::swap(&mut old.runs_seen, &mut snapshot.runs_seen);
            std::mem::swap(&mut old.runs_read, &mut snapshot.runs_read);
            std::mem::swap(&mut old.runs_missing, &mut snapshot.runs_missing);
            std::mem::swap(&mut old.runs_unread, &mut snapshot.runs_unread);
            std::mem::swap(&mut old.run_index, &mut snapshot.run_index);
        } else if snapshot.run_index.files().is_empty()
            && snapshot.runs_unread.is_none()
            && snapshot.runs_missing.is_none()
        {
            snapshot.load_runs(campaign);
        }
        if let Some(run) = &mut self.run
            && !snapshot.run_index.files().is_empty()
        {
            run.run_index = snapshot.run_index.clone();
        }
        if keep_names && let Some(old) = &self.snapshot {
            snapshot.keep_known_names(old);
        }
        if self.snapshot.as_ref().is_some_and(|old| {
            old.saved_options.folder.as_str() != snapshot.saved_options.folder.as_str()
        }) {
            self.deleted_run = RunDeletions::default();
        }
        self.settings.read(&snapshot.saved_options);
    }
    fn land(&mut self, landed: reading::Landed) {
        let reading::Landed {
            kind,
            result,
            basis,
        } = landed;
        match result {
            Ok(mut snapshot) => {
                self.take_read(
                    &mut snapshot,
                    kind == reading::Kind::Refresh,
                    &basis.campaign,
                );
                snapshot.basis = Some(basis);
                self.note_run_folder(&mut snapshot);
                self.snapshot = Some(snapshot);
                self.end_reused_removals();
                self.follow_run_folder();
            }
            Err(e) => {
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.basis = Some(basis);
                }
                self.forget_ready_lines();
                self.fail(e);
            }
        }
    }
    fn follow_reads(&mut self, inputs: reading::Inputs<'_>) {
        if !self.reading.busy()
            && self
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.basis.as_ref())
                .is_some_and(|basis| !basis.holds(inputs))
        {
            self.want_refresh();
        }
    }
    fn follow_run_folder(&mut self) {
        let copied = self.run.as_mut().and_then(|run| {
            run.copied.take().filter(|seen| seen.holds())?;
            run.path().map(std::path::Path::to_owned)
        });
        if (copied.is_some()
            || self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| !snapshot.runs_seen.holds()))
            && let Some(active) = self.active.clone()
        {
            self.read_run_list(&active, copied.as_deref());
        }
    }
    fn reload_snapshot(&mut self, active: &Campaign, modules: &[Module]) {
        self.reading.step(reading::Event::ReadNow);
        match FreshRead::make(active, modules) {
            Ok(read) => self.install_read(read, false),
            Err(e) => {
                self.forget_ready_lines();
                self.fail(e);
            }
        }
    }
    fn take_refused_read(&mut self, read: FreshRead) {
        self.reading.step(reading::Event::ReadNow);
        self.install_read(read, true);
    }
    fn recheck_refusal(&mut self, read: FreshRead, refusal: Invalid) -> Invalid {
        self.take_refused_read(read);
        self.draft_refusal().unwrap_or(refusal)
    }
    fn install_read(&mut self, read: FreshRead, keep_names: bool) {
        let FreshRead {
            mut snapshot,
            basis,
        } = read;
        self.take_read(&mut snapshot, keep_names, &basis.campaign);
        snapshot.basis = Some(basis);
        self.note_run_folder(&mut snapshot);
        self.snapshot = Some(snapshot);
        self.end_reused_removals();
        self.note_run_facts();
    }
    fn clear_creature_block(&mut self) {
        if self.error_text() == Some(BLOCKED_BY_CREATURE) {
            self.error = None;
        }
    }
    fn save_creature(&mut self, active: &Campaign, modules: &[Module]) {
        let Some(editor) = &mut self.creature else {
            return;
        };
        let made_up = editor.made_up_id();
        let copy = if let Some(copy) = &editor.copy {
            let Some(draft) = &mut self.draft else {
                return;
            };
            let target = match copy.destination(draft) {
                CopyTarget::Choose => return,
                CopyTarget::Row(at) => Some(at),
                CopyTarget::NewRow => None,
            };
            Some((draft, target, copy.id))
        } else {
            None
        };
        match editor.save(&active.path) {
            Ok(made) => {
                let made = Duplicated {
                    group: false,
                    path: editor.path.clone(),
                    made,
                    name: editor.fields.name.trim().to_owned(),
                    from: String::new(),
                    groups_left: 0,
                };
                if let Some((draft, target, id)) = copy {
                    if let Some(at) = target {
                        draft.setup.roster[at].creature = Some(EntryRef::id(id));
                    } else {
                        draft.add_rows(Addition::Named(made.name.clone()), |draft| {
                            draft.add(id, false);
                        });
                    }
                }
                self.creature = None;
                self.focus_search = true;
                self.refresh_after_write(active, modules);
                if let Some(id) = made_up {
                    self.add_made_creature(id);
                    let id = Removal(id);
                    self.made_creatures.insert(id, made);
                    Self::record_kept(
                        &mut self.removals,
                        self.active.as_ref(),
                        KeptResult::CreatureMade(id),
                    );
                }
            }
            Err(e) => editor.error = Some(e),
        }
    }

    pub fn new_creature(&mut self) {
        if self.creature_dirty() {
            self.fail(BLOCKED_BY_CREATURE.to_owned());
            return;
        }
        self.clear_notice();
        self.open_creature_form(CreatureEditor::made_up());
    }
    fn refresh_after_write(&mut self, active: &Campaign, modules: &[Module]) {
        self.error = None;
        self.reload_snapshot(active, modules);
        self.saved = true;
    }
    fn after_panes(&mut self, step: Option<CreatureStep>) {
        match step {
            Some(CreatureStep::Close) => {
                self.clear_notice();
                if let Some(form) = self.creature.take().filter(CreatureEditor::dirty) {
                    self.discarded_creature = Some(form);
                    self.stamp_kept(KeptResult::CreatureDiscarded);
                }
                self.clear_creature_block();
                self.focus_search = true;
            }
            None => {}
        }
    }
    fn start_run(
        &self,
        campaign: &Campaign,
        modules: &[Module],
    ) -> Result<crate::encounter_run::Run, ActFault> {
        if self.open_fight() == OpenFight::Going {
            return Err(BLOCKED_BY_RUN.into());
        }
        let draft = self
            .draft
            .as_ref()
            .ok_or("Select a saved encounter first.")?;
        if draft.dirty() {
            return Err("Save the encounter before running it.".into());
        }
        let fresh = Draft::open(&campaign.path, &draft.path)?;
        if fresh.baseline != draft.baseline {
            return Err("The encounter changed on disk. Reload it before running.".into());
        }
        let snapshot = fresh.check_now(campaign, modules, self.snapshot.as_ref())?;
        let mut rows = Vec::new();
        let mut placed = 0usize;
        let mut automatic_hp = Vec::new();
        for (index, slot) in fresh.setup.roster.iter().enumerate() {
            let row = || roster_row(index, slot, &snapshot);
            let reference = slot.creature.as_ref().ok_or(PARTY_FROM_CAMPAIGN)?;
            let id = snapshot.catalogue.resolve_ref(reference)?;
            let synced = fresh.setup.combat_sync
                && snapshot
                    .creature_by_id(id)
                    .is_some_and(Creature::synced_sheet);
            let starting = if synced {
                Mapping::new()
            } else {
                slot.initial.clone()
            };
            let present = match slot.extra.get("initial_presence").and_then(Value::as_str) {
                None | Some("active") => true,
                Some("absent" | "removed") => false,
                Some(_) => {
                    return Err(
                        format!("{}: Splat cannot tell if it starts in the fight.", row()).into(),
                    );
                }
            };
            let overrides = groups::view::checked_changes(&slot.overrides)
                .map_err(|error| format!("{}: {error}", row()))?;
            let entry =
                snapshot
                    .npc_names
                    .run_entry(&snapshot.catalogue, id, overrides.name.as_deref());
            let mut participant = crate::encounter_run::Participant::with_overrides(
                slot.key.clone(),
                slot.side.clone(),
                entry,
                &starting,
                &overrides,
                present,
            )?;
            participant.initiative_group = slot
                .extra
                .get("initiative_group")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let Some(role) = slot.controller.get("role").and_then(Value::as_str) {
                participant.npc = role != "player";
            }
            let count = slot.count();
            let end = placed + usize::try_from(count.max(1)).unwrap_or(1);
            if !slot.initial.contains_key("hp") && crate::encounter_run::is_player(&participant) {
                automatic_hp.extend(placed..end);
            }
            placed = end;
            rows.push((participant, count));
        }
        let participants = crate::encounter_run::keyed(&[], rows);
        let mut run_setup = fresh.setup.clone();
        for slot in &mut run_setup.roster {
            if let Some(reference) = &mut slot.creature
                && (reference.id.is_some() || reference.key.is_some())
            {
                reference.link = None;
            }
        }
        let setup = serde_yaml_ng::to_string(&run_setup).map_err(|e| e.to_string())?;
        let entry = Entry::parse(&fresh.path, &fresh.source)?;
        let mut run = crate::encounter_run::Run::new(
            entry.id,
            fresh.name,
            participants,
            format!(
                "{}\n\n{}\n\nPhases, assumptions, completion conditions, and limits are resolved manually.\n\n```yaml\n{setup}\n```",
                splat::content::list_formats::prose(&entry),
                crate::encounter_run::SETUP_HEADING,
            ),
        )?;
        run.set_sides(Sides::from_encounter(&fresh.setup.sides));
        run.set_inspiration(snapshot.saved_options.rules.inspiration());
        run.configure_storage(
            campaign.id,
            &snapshot.runs_directory(campaign)?,
            snapshot.saved_options.rules.initiative.clone(),
        )?;
        run.guard_campaign(&campaign.path);
        if fresh.setup.combat_sync && campaign.dndbeyond_campaign_id.is_some() {
            run.keep_party_synced();
        }
        run.starting_hp(automatic_hp, self.carry.as_ref());
        Ok(run)
    }
    pub fn tick_sync(
        &mut self,
        ctx: &StateContext,
        login: Option<&crate::auth::Login>,
        active: Option<&Campaign>,
        party: &mut crate::party::Party,
    ) {
        if let Some(run) = &mut self.run {
            for record in run.tick_sync(
                ctx,
                login,
                active.and_then(|c| c.dndbeyond_campaign_id.as_deref()),
            ) {
                party.take_read(record);
            }
            run.autosave();
        }
    }
    pub fn restore_run(&mut self, path: &std::path::Path, campaign: &Campaign) {
        if self.run.is_some() {
            return;
        }
        match crate::encounter_run::Run::open(path, campaign.id) {
            Ok(mut run) => {
                run.guard_campaign(&campaign.path);
                self.install_run(run);
                self.go_to_run = Some(RunEntry::Open);
            }
            Err(error) => {
                self.fail(format!("The last open fight did not reopen: {error}"));
            }
        }
    }
    pub fn run_reads(&mut self, planned: crate::encounter_run::PlannedGroups) {
        let Some(run) = &mut self.run else {
            return;
        };
        if let Some(snapshot) = &self.snapshot {
            run.set_roster_names(snapshot.revision, &snapshot.known_creature_names);
            run.set_reads(snapshot.revision, snapshot.groups.shared(), &snapshot.scale);
            run.set_creatures(snapshot.run_creatures());
            run.party = Some(Arc::clone(snapshot.run_party()));
        }
        run.planned = planned;
    }
    pub fn close_shown_run(&mut self, active: &Campaign, pending_forms: bool) {
        let Some(run) = self.run.take() else {
            return;
        };
        let fault = run.remove_untouched_setup(pending_forms);
        let closed = run.path().map(std::path::Path::to_owned);
        drop(run);
        self.read_run_list(active, closed.as_deref());
        if let Some(error) = fault {
            self.fail(error);
        }
    }
    fn note_run_folder(&mut self, snapshot: &mut Snapshot) {
        let campaign = self.active.as_ref().map(|campaign| campaign.id);
        if let Some(error) = snapshot.runs_missing.take()
            && campaign.is_some()
            && self.runs_known == campaign
        {
            snapshot.runs_unread = Some(error);
        }
        if !snapshot.runs.is_empty()
            || !snapshot.unread_files.is_empty()
            || snapshot.runs_unread.is_some()
        {
            self.runs_known = campaign;
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn refresh_now(&mut self, active: &Campaign, modules: &[Module]) {
        self.reload_snapshot(active, modules);
    }
    pub fn read_runs_again(&mut self, active: &Campaign) {
        self.read_run_list(active, None);
    }

    fn read_run_list(&mut self, active: &Campaign, written: Option<&std::path::Path>) {
        let Some(mut s) = self.snapshot.take() else {
            return;
        };
        let directory = s.runs_directory(active);
        s.runs_seen = splat_campaign::changes::Seen::begin(
            directory
                .as_deref()
                .ok()
                .map(|directory| (directory, &splat_campaign::changes::ANY)),
        );
        let read = directory
            .map_err(crate::encounter_run::RunFolderFault::Setting)
            .and_then(|dir| {
                let mut files = s.run_index.files();
                match written {
                    Some(path) => files.after_write(&dir, active.id, path).map(Some),
                    None => files.changes(
                        &dir,
                        active.id,
                        s.runs_unread.is_some() || s.runs.is_empty(),
                    ),
                }
            });
        if let Some(read) = read.transpose() {
            let missing = matches!(read, Err(crate::encounter_run::RunFolderFault::Missing(_)));
            s.take_run_list(read, missing);
        }
        self.note_run_folder(&mut s);
        self.snapshot = Some(s);
        self.note_run_facts();
    }

    fn start_blocked(&self) -> Option<&'static str> {
        if self.open_fight() == OpenFight::Going {
            Some(BLOCKED_BY_RUN)
        } else if self.creature_dirty() {
            Some(BLOCKED_BY_CREATURE)
        } else if self.draft_dirty() {
            Some(BLOCKED_BY_DRAFT)
        } else {
            None
        }
    }

    fn discard_draft(&mut self, active: &Campaign) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        self.clear_notice();
        self.creature = None;
        self.plan_on_save = false;
        if draft.baseline.is_none() {
            self.from_session = None;
        }
        if draft.baseline.is_some() {
            match Draft::open(&active.path, &draft.path) {
                Ok(d) => self.draft = Some(d),
                Err(e) => self.fail(e),
            }
        }
        if matches!(self.error, Some(EditorMessage::Refused(_))) {
            self.error = None;
        }
        self.validated = None;
        self.discarded = Some(draft);
        self.discarded_group = None;
        self.stamp_kept(KeptResult::Discarded);
        true
    }
    fn undo_discard(&mut self) {
        self.draft = self.discarded.take();
        self.message = None;
        self.error = None;
    }
    fn expire_discards(&mut self) {
        if self.draft.as_ref().is_some_and(Draft::dirty) {
            self.discarded = None;
        }
        if self.group_draft.as_ref().is_some_and(GroupDraft::dirty) {
            self.discarded_group = None;
        }
    }

    fn stamp_kept(&mut self, kind: KeptResult) {
        Self::record_kept(&mut self.kept, self.active.as_ref(), kind);
    }

    fn record_kept(
        kept: &mut design::Results<KeptOwner, KeptMark>,
        active: Option<&Campaign>,
        kind: KeptResult,
    ) {
        if let Some(root) = active.map(|active| active.path.clone()) {
            kept.record(KeptMark(KeptOwner { root, kind }));
        }
    }

    fn kept_results(&mut self, page: bool) -> Vec<KeptResult> {
        self.expire_discards();
        let folder = |kind| {
            (
                KeptResult::FolderDiscarded(kind),
                self.settings.folder(kind).discarded(),
                false,
            )
        };
        let alive = [
            (
                KeptResult::Discarded,
                self.discarded.is_some(),
                self.encounter_undo_ready(),
            ),
            (
                KeptResult::GroupDiscarded,
                self.discarded_group.is_some(),
                self.group_undo_ready(),
            ),
            (
                KeptResult::CreatureDiscarded,
                self.discarded_creature.is_some(),
                !page && self.creature_undo_ready(),
            ),
            (KeptResult::Saved, self.message.is_some(), page),
            (
                KeptResult::RulesDiscarded,
                self.discarded_rules.is_some(),
                false,
            ),
            folder(CombatFolder::Runs),
            folder(CombatFolder::Encounters),
            folder(CombatFolder::Groups),
            (KeptResult::HouseRuleMade, self.made_rule.is_some(), false),
        ];
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return Vec::new();
        };
        let held = alive.map(|(_, held, _)| held);
        if self.kept_seen.as_ref().is_none_or(|(revision, seen, at)| {
            *revision != self.kept.revision() || *seen != held || *at != root
        }) {
            for (kind, held, _) in alive {
                if !held {
                    self.kept.owner_changed(&KeptOwner {
                        root: root.clone(),
                        kind,
                    });
                }
            }
            self.kept_seen = Some((self.kept.revision(), held, root.clone()));
        }
        self.kept
            .newest_first(root.as_path())
            .map(|shown| shown.value().0.kind)
            .filter(|kind| alive.iter().any(|(k, _, here)| k == kind && *here))
            .collect()
    }

    fn removal_lines<'f>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        view: RemovalView,
    ) {
        let rows =
            self.removal_index
                .get(self.removals.revision(), (root.to_owned(), view), || {
                    self.removals
                        .positions(root)
                        .filter_map(|(at, shown)| {
                            let kind = shown.value().0.kind;
                            let here = match view {
                                RemovalView::List => true,
                                RemovalView::Editor(id) | RemovalView::Group(id) => {
                                    id.is_some_and(|id| kind == KeptResult::Duplicated(id))
                                        || matches!(
                                            (view, kind),
                                            (RemovalView::Editor(_), KeptResult::CreatureMade(_))
                                        )
                                }
                            };
                            here.then_some(at)
                        })
                        .collect()
                });
        for shown in self.removals.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |mark| self.kept_outcome(mark.0.kind)));
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "the run’s and the save’s words are kept as words"
    )]
    fn kept_outcome(&self, kind: KeptResult) -> design::outcome::KeptOutcome<FooterPress> {
        use design::outcome::{Said, Sentence, UndoStep, Verb};
        let discard = |name, gone| discard_outcome(name, gone, FooterPress::Undo);
        match kind {
            KeptResult::Discarded => self.discarded.as_ref().map_or_else(
                || discard(String::new(), false),
                |draft| discard(draft.name.clone(), draft.recovery.file_gone()),
            ),
            KeptResult::GroupDiscarded => self.discarded_group.as_ref().map_or_else(
                || discard(String::new(), false),
                |draft| discard(draft.name(), draft.file_gone()),
            ),
            KeptResult::Ready(id) => {
                let name = self
                    .kept_ready
                    .get(&id)
                    .map_or("", |kept| kept.name.as_str());
                Said::new(crate::sentence!("Kept “{}” in Ready.", name))
                    .undo(
                        UndoStep::of(Verb::Change, format!("Ready status for {name}"))
                            .pressed_as(FooterPress::UndoRemoval),
                    )
                    .into()
            }
            KeptResult::Duplicated(id) => {
                let noun = if self.duplicated.get(&id).is_some_and(|made| made.group) {
                    "group"
                } else {
                    "encounter"
                };
                let (name, from, groups) = self.duplicated.get(&id).map_or(("", "", 0), |made| {
                    (made.name.as_str(), made.from.as_str(), made.groups_left)
                });
                let made = crate::sentence!("Made “{}” from “{}”.", name, from);
                let words = match groups {
                    0 => made,
                    1 => made.then(crate::sentence!("One group stayed with the original.")),
                    n => made.then(crate::sentence!("{} groups stayed with the original.", n)),
                };
                Said::new(words)
                    .undo(
                        UndoStep::of(Verb::Copy, format!("{noun} {name}"))
                            .pressed_as(FooterPress::UndoRemoval),
                    )
                    .into()
            }
            KeptResult::CreatureMade(id) => {
                let name = self
                    .made_creatures
                    .get(&id)
                    .map_or("", |made| made.name.as_str());
                Said::new(crate::sentence!("Made creature “{}”.", name))
                    .undo(
                        UndoStep::of(Verb::Make, format!("creature {name}"))
                            .pressed_as(FooterPress::UndoRemoval),
                    )
                    .into()
            }
            KeptResult::CreatureDiscarded => discard(
                self.discarded_creature
                    .as_ref()
                    .map_or_else(String::new, CreatureEditor::shown_name),
                false,
            ),
            KeptResult::Removed(id) => {
                let (noun, name) = self.removed.get(&id).map_or(("encounter", ""), |removed| {
                    (removed.noun(), removed.name.as_str())
                });
                Said::new(crate::sentence!("Deleted {} “{}”.", noun, name))
                    .undo(
                        UndoStep::of(Verb::Delete, format!("{noun} {name}"))
                            .pressed_as(FooterPress::UndoRemoval),
                    )
                    .into()
            }
            KeptResult::Saved => Said::new(
                self.message
                    .as_deref()
                    .and_then(Sentence::outside)
                    .unwrap_or(crate::sentence!("Saved.")),
            )
            .into(),
            KeptResult::RulesDiscarded => options_discarded(),
            KeptResult::FolderDiscarded(kind) => folder_discarded(kind),
            KeptResult::HouseRuleMade => self.made_rule_outcome(),
        }
    }

    fn kept_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        kinds: &[KeptResult],
    ) -> Vec<design::outcome::KeptLine<'f, FooterPress>> {
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return Vec::new();
        };
        kinds
            .iter()
            .filter_map(|kind| {
                self.kept
                    .get(&KeptOwner {
                        root: root.clone(),
                        kind: *kind,
                    })
                    .map(|shown| shown.outcome(frame, |_| self.kept_outcome(*kind)))
            })
            .collect()
    }

    fn list_lines<'f>(
        &mut self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
    ) {
        self.deleted_run.visible(frame, |shown| {
            messages.kept(shown.outcome(frame, |deleted| {
                deleted.outcome(FooterPress::UndoDeletedRun)
            }));
        });
        let kinds = self.kept_results(true);
        for line in self.kept_lines(frame, &kinds) {
            messages.kept(line);
        }
        if let Some(root) = &self.active {
            self.removal_lines(messages, frame, &root.path, RemovalView::List);
        }
        if let Some(error) = self.error_text() {
            let fault =
                design::outcome::FaultMessage::new(&EncounterFault::Failed(error.to_owned()));
            messages.outcome(fault);
        }
        if let Some(folder) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.runs_unread.clone())
        {
            messages.outcome(
                design::outcome::FaultMessage::new(&EncounterFault::RunFolder(folder)).choice(
                    design::outcome::Choice::new(
                        design::outcome::MessageChoice::Choice("Edit run folder"),
                        FooterPress::ChooseFolder,
                    ),
                ),
            );
        }
    }

    fn undo_by_ticket(
        &mut self,
        ticket: design::results::Ticket,
        campaign: Option<(&Campaign, &[Module])>,
    ) {
        let Some((active, _)) = campaign else { return };
        let mut kept = std::mem::take(&mut self.kept);
        let _ = kept.undo(&ticket, &active.path).apply(|mark| {
            if self.undo_kept(mark.0.kind, campaign) {
                Ok(())
            } else {
                Err(())
            }
        });
        self.kept = kept;
    }

    fn undo_removal(
        &mut self,
        ticket: design::results::Ticket,
        campaign: Option<(&Campaign, &[Module])>,
    ) {
        let Some((active, _)) = campaign else { return };
        let mut removals = std::mem::take(&mut self.removals);
        let _ = removals.undo(&ticket, &active.path).apply(|mark| {
            if self.undo_kept(mark.0.kind, campaign) {
                Ok(())
            } else {
                Err(())
            }
        });
        self.removals = removals;
        self.end_gone_removals();
    }

    fn end_reused_removals(&mut self) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let catalogue = &snapshot.catalogue;
        let reused = |id, path: &str| {
            catalogue
                .unreadable
                .get(&id)
                .is_some_and(|note| note.duplicate)
                || catalogue
                    .entries
                    .get(&id)
                    .is_some_and(|entry| entry.entry.path != path)
        };
        self.kept_ready.retain(|id, kept| {
            !reused(id.0, &kept.path)
                && snapshot
                    .templates
                    .first_with_id(id.0)
                    .is_none_or(|row| row.path == kept.path && row.repeatable)
                && kept.act.file_state().changed_file().is_none()
        });
        let keep_copy = |id: &Removal, copy: &mut Duplicated| {
            !reused(id.0, &copy.path) && copy.made.file_state().changed_file().is_none()
        };
        self.duplicated.retain(keep_copy);
        self.made_creatures.retain(keep_copy);
        let listed = |id| {
            snapshot.templates.first_with_id(id).is_some() || snapshot.groups.by_id(id).is_some()
        };
        self.removed.retain(|_, removed| {
            !listed(removed.id) && removed.act.file_state().changed_file().is_none()
        });
        self.end_gone_removals();
    }

    fn end_gone_removals(&mut self) {
        let removed = &self.removed;
        let duplicated = &self.duplicated;
        let kept_ready = &self.kept_ready;
        let made_creatures = &self.made_creatures;
        self.removals.end_unreachable(|mark| match mark.0.kind {
            KeptResult::Removed(id) => removed.contains_key(&id),
            KeptResult::Duplicated(id) => duplicated.contains_key(&id),
            KeptResult::Ready(id) => kept_ready.contains_key(&id),
            KeptResult::CreatureMade(id) => made_creatures.contains_key(&id),
            _ => true,
        });
    }

    fn record_editor_results(&mut self) {
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return;
        };
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let key = draft.results_key.id();
        let watch = draft.results_key.clone();
        let owner = |kind, slot| EditorOwner {
            root: root.clone(),
            draft: key,
            kind,
            slot,
        };
        if std::mem::take(&mut draft.results_ended) {
            self.editor_results
                .end_unreachable(|mark| mark.owner.root != root || mark.owner.draft != key);
        }
        for undo in draft.take_new_results() {
            self.editor_results.record(EditorMark {
                owner: owner(undo.kind(), undo.slot()),
                draft: watch.watch(),
                undo,
            });
        }
        self.editor_results
            .end_unreachable(|mark| mark.owner.draft != key || mark.undo.holds(draft));
    }

    fn editor_result_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
    ) -> Vec<design::outcome::KeptLine<'f, FooterPress>> {
        let (Some(root), Some(draft)) = (self.active.as_ref(), self.draft.as_ref()) else {
            return Vec::new();
        };
        let key = draft.results_key.id();
        let results: Vec<_> = self
            .editor_results
            .newest_first(root.path.as_path())
            .filter(|shown| shown.value().owner.draft == key)
            .collect();
        let mut places = row_places(
            results
                .iter()
                .filter_map(|shown| shown.value().undo.named_row()),
            draft
                .setup
                .roster
                .iter()
                .enumerate()
                .map(|(at, slot)| (slot.key.as_str(), at, None)),
        );
        results
            .into_iter()
            .map(|shown| {
                shown.outcome(frame, |mark| {
                    let mut place = places.remove(mark.owner.slot.as_str());
                    if place.is_some()
                        && let DraftUndo::Added { rows, .. } = &mark.undo
                        && rows.len() > 1
                    {
                        let positions = draft
                            .setup
                            .roster
                            .iter()
                            .enumerate()
                            .filter(|(_, row)| rows.contains(row))
                            .map(|(at, _)| (at + 1).to_string())
                            .collect::<Vec<_>>();
                        place = Some(format!("rows {}", positions.join(", ")));
                    }
                    mark.undo.outcome(place)
                })
            })
            .collect()
    }

    fn editor_lines<'f>(
        &mut self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        groups_reason: Option<(EncounterFault, String)>,
        unread: Option<UnreadRows>,
    ) {
        use design::outcome::FaultMessage;
        self.record_member_results();
        self.record_editor_results();
        self.drop_line(model::Roster::Encounter, messages);
        for line in self.editor_result_lines(frame) {
            messages.kept(line);
        }
        let kinds = self.kept_results(false);
        for line in self.kept_lines(frame, &kinds) {
            messages.kept(line);
        }
        let id = self.draft.as_ref().map(|draft| Removal(draft.id));
        self.removal_lines(messages, frame, root, RemovalView::Editor(id));
        self.choice_line(messages, frame, root);
        for line in self.separation_lines(frame, root) {
            messages.kept(line);
        }
        self.member_lines(
            messages,
            frame,
            root,
            self.draft.iter().flat_map(|d| &d.groups),
        );
        if let Some(error) = self.separation_failure() {
            messages.outcome(FaultMessage::new(&EncounterFault::SeparationFailed(error)));
        }
        let (groups_reason, groups_cause) = groups_reason.unzip();
        if let Some(error) = self.error.clone()
            && groups_cause.as_deref() != Some(error.text())
        {
            let refused = self.current_start_refusal();
            let fault = if let Some(shown) = refused {
                EncounterFault::StartRefused(shown.answer.clone())
            } else {
                error.fault()
            };
            let mut message = FaultMessage::new(&fault);
            if let Some(shown) = refused.filter(|shown| shown.replacement().is_some()) {
                message = message.choice(design::outcome::Choice::new(
                    design::outcome::MessageChoice::Choice("Replace missing creature"),
                    FooterPress::ReplaceMissing(shown.press),
                ));
            }
            messages.outcome(message);
        }
        if let Some(reason) = groups_reason {
            messages.outcome(FaultMessage::new(&reason));
        }
        for fault in self.draft.iter().flat_map(|draft| &draft.group_faults) {
            messages.outcome(FaultMessage::new(fault));
        }
        if let Some(unread) = unread {
            for fault in unread.faults() {
                let file = fault.file.as_deref().map(|path| (root, path));
                messages.outcome(unread_message::<FooterPress>(&fault.fault, file));
            }
        }
    }

    fn editor_press(
        &mut self,
        ctx: &StateContext,
        press: design::outcome::Press<FooterPress>,
        active: &Campaign,
        campaigns: &Campaigns,
    ) {
        let modules = campaigns.modules();
        let Some(ticket) = press.ticket else {
            return;
        };
        match press.id {
            FooterPress::Undo => self.undo_by_ticket(ticket, Some((active, modules))),
            FooterPress::UndoDeletedRun => match self.deleted_run.undo(ticket) {
                Ok(()) => {
                    self.error = None;
                    self.read_runs_again(active);
                }
                Err(design::results::ByTicket::Failed(error)) => {
                    self.fail(format!("The fight did not come back: {error}"))
                }
                Err(design::results::ByTicket::Gone) => {}
            },
            FooterPress::UndoRemoval => self.undo_removal(ticket, Some((active, modules))),
            FooterPress::UndoSeparation => self.undo_separation(ctx, ticket, active),
            FooterPress::UndoPackageChoice => self.undo_package_choice(active, campaigns, ticket),
            FooterPress::UndoMember => self.undo_member(ticket),
            FooterPress::UndoEditor => self.undo_editor(ticket),
            FooterPress::ChooseFolder
            | FooterPress::EditHouseRule
            | FooterPress::ReplaceMissing(_)
            | FooterPress::MoveRuns(_)
            | FooterPress::SaveWithoutMoving(_)
            | FooterPress::KeepMine => {}
        }
    }

    fn undo_editor(&mut self, ticket: design::results::Ticket) {
        let (Some(active), Some(draft)) = (&self.active, &mut self.draft) else {
            return;
        };
        let _ = self
            .editor_results
            .undo(&ticket, &active.path)
            .apply(|mark| {
                if draft.results_key.id() != mark.owner.draft || !mark.undo.holds(draft) {
                    return Err(());
                }
                draft.undo_result(&mark.undo);
                self.expanded = None;
                Ok(())
            });
    }

    fn record_member_results(&mut self) {
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return;
        };
        let drafts = self.group_draft.iter_mut().chain(
            self.draft
                .iter_mut()
                .flat_map(|draft| draft.groups.iter_mut()),
        );
        for draft in drafts {
            let key = draft.results_key();
            if std::mem::take(&mut draft.results_ended) {
                self.member_results
                    .end_unreachable(|mark| mark.owner.draft != key);
            }
            for mut undo in draft.take_member_new() {
                if let groups::MemberUndo::Removed { index, .. } = &mut undo {
                    for place in removed_places(&self.member_results, &root, key) {
                        if place <= *index {
                            *index += 1;
                        }
                    }
                }
                self.member_results.record(MemberMark {
                    owner: MemberOwner {
                        root: root.clone(),
                        draft: key,
                        row: undo.row_id(),
                    },
                    draft: draft.results_watch(),
                    undo,
                });
            }
            self.member_results
                .end_unreachable(|mark| mark.owner.draft != key || mark.undo.holds(draft));
        }
    }

    fn member_lines<'f, 'd>(
        &self,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        groups: impl Iterator<Item = &'d GroupDraft>,
    ) {
        let drafts: std::collections::HashMap<_, _> =
            groups.map(|draft| (draft.results_key(), draft)).collect();
        let results: Vec<_> = self
            .member_results
            .newest_first(root)
            .filter(|shown| drafts.contains_key(&shown.value().owner.draft))
            .collect();
        let mut places = row_places(
            results.iter().filter_map(|shown| {
                let mark = shown.value();
                let (groups::MemberUndo::Added { name, .. }
                | groups::MemberUndo::Moved { name, .. }) = &mark.undo
                else {
                    return None;
                };
                Some((mark.owner.row, name.as_str()))
            }),
            drafts.values().flat_map(|&draft| {
                let group = (drafts.len() > 1).then_some(draft);
                draft
                    .member_ids()
                    .enumerate()
                    .map(move |(at, id)| (id, at, group))
            }),
        );
        for shown in results {
            messages.kept(shown.outcome(frame, |mark| {
                mark.outcome(
                    places.remove(&mark.owner.row),
                    &drafts[&mark.owner.draft].name(),
                )
            }));
        }
    }

    fn separation_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
    ) -> Vec<design::outcome::KeptLine<'f, FooterPress>> {
        splat_content_ui::file_act::named_separations(
            frame,
            &self.separation_names,
            root.to_owned(),
            &self.separations,
            root,
            |_| Some(root),
            None,
        )
        .map(|(shown, file, step)| {
            shown.outcome(frame, |result| {
                design::outcome::Said::new(outcome_words(
                    &result.data.change.0.identity_message(&file),
                ))
                .undo(step.pressed_as(FooterPress::UndoSeparation))
                .into()
            })
        })
        .collect()
    }

    fn undo_member(&mut self, ticket: design::results::Ticket) {
        let Some(active) = &self.active else { return };
        let Some(shown) = self.member_results.get_by(&ticket) else {
            return;
        };
        let mark = shown.value();
        let absent = match &mark.undo {
            groups::MemberUndo::Removed { index, .. } => {
                removed_places(&self.member_results, &active.path, mark.owner.draft)
                    .partition_point(|place| place < index)
            }
            _ => 0,
        };
        let result = self
            .member_results
            .undo(&ticket, &active.path)
            .apply(|mark| {
                let draft = self
                    .group_draft
                    .iter_mut()
                    .chain(
                        self.draft
                            .iter_mut()
                            .flat_map(|draft| draft.groups.iter_mut()),
                    )
                    .find(|draft| draft.results_key() == mark.owner.draft);
                draft.ok_or(())?.undo_member_result(&mark.undo, absent)
            });
        if result.is_ok() {
            self.expanded = None;
        }
    }

    fn refresh_file_results(&mut self) {
        self.sweep_file_results(&design::results::FileEvent::Reload);
    }

    pub fn end_superseded(&mut self) {
        self.sweep_file_results(&design::results::FileEvent::Superseded);
        self.kept_ready.retain(|_, kept| !kept.act.superseded());
        self.duplicated.retain(|_, copy| !copy.made.superseded());
        self.made_creatures
            .retain(|_, copy| !copy.made.superseded());
        self.removed.retain(|_, removed| !removed.act.superseded());
        self.end_gone_removals();
    }

    fn sweep_file_results(&mut self, event: &design::results::FileEvent<'_>) {
        if let Some(active) = &self.active {
            self.kept.end_if(
                &KeptOwner {
                    root: active.path.clone(),
                    kind: KeptResult::HouseRuleMade,
                },
                &mut self.made_rule,
                |made| event.ends(&made.act),
            );
        }
        self.separations.files_changed(event, |value| value.act());
        self.package_choices
            .files_changed(event, |value| value.act());
    }

    fn end_separation_failure(&mut self, root: &std::path::Path, path: &str) {
        if self
            .separation_error
            .as_ref()
            .is_some_and(|failure| failure.root == root && failure.path == path)
        {
            self.separation_error = None;
        }
    }

    fn separation_failure(&self) -> Option<String> {
        let root = &self.active.as_ref()?.path;
        self.separation_error
            .as_ref()
            .filter(|failure| failure.root == *root)
            .map(|failure| failure.words.clone())
    }

    fn undo_separation(
        &mut self,
        ctx: &StateContext,
        ticket: design::results::Ticket,
        active: &Campaign,
    ) {
        match self
            .separations
            .undo(&ticket, &active.path)
            .apply(|result| {
                let separation = &result.data;
                separation
                    .change
                    .0
                    .undo(&self.world_texts, active)
                    .map(|()| separation.path.clone())
                    .map_err(|error| (separation.path.clone(), error))
            }) {
            Ok((_, path)) => {
                self.end_separation_failure(&active.path, &path);
                note_identity_changed(ctx);
            }
            Err(design::results::ByTicket::Failed((path, error))) => {
                self.separation_error = Some(SeparationFailure {
                    root: active.path.clone(),
                    path,
                    words: error,
                });
            }
            Err(design::results::ByTicket::Gone) => {}
        }
    }

    fn undo_kept(&mut self, kind: KeptResult, campaign: Option<(&Campaign, &[Module])>) -> bool {
        match kind {
            KeptResult::Saved => false,
            KeptResult::HouseRuleMade => {
                let (Some(made), Some((active, _))) = (&self.made_rule, campaign) else {
                    return false;
                };
                match made.act.undo() {
                    Ok(()) => {
                        self.made_rule = None;
                        self.reload(active.clone());
                        true
                    }
                    Err(error) => {
                        self.fail(error);
                        false
                    }
                }
            }
            KeptResult::RulesDiscarded => match self.discarded_rules.take() {
                Some(rules) => {
                    self.settings.rules = rules;
                    true
                }
                None => false,
            },
            KeptResult::FolderDiscarded(kind) => self.settings.folder_mut(kind).undo_discard(),
            KeptResult::Discarded => {
                self.undo_discard();
                true
            }
            KeptResult::GroupDiscarded => {
                self.group_draft = self.discarded_group.take();
                self.message = None;
                self.error = None;
                true
            }
            KeptResult::Ready(id) => {
                let (Some(kept), Some((active, modules))) = (self.kept_ready.get(&id), campaign)
                else {
                    return false;
                };
                use splat_content_ui::file_act::Restore;
                match Restore::Ready(&kept.act, &active.path, &kept.path)
                    .put_back(|error| error.note_words(&kept.path))
                {
                    Ok(()) => {
                        self.kept_ready.remove(&id);
                        self.refresh_after_write(active, modules);
                        true
                    }
                    Err(error) => {
                        self.fail(error);
                        false
                    }
                }
            }
            KeptResult::Duplicated(id) => self.undo_duplicate(id, campaign),
            KeptResult::CreatureMade(id) => self.undo_made_creature(id, campaign),
            KeptResult::CreatureDiscarded => {
                if !self.creature_undo_ready() {
                    return false;
                }
                if self.creature_dirty() {
                    self.fail(BLOCKED_BY_CREATURE.to_owned());
                    return false;
                }
                let Some(editor) = self.discarded_creature.take() else {
                    return false;
                };
                self.creature = Some(editor);
                self.editor_pane = EditorPane::Add;
                self.error = None;
                true
            }
            KeptResult::Removed(id) => {
                let Some(noun) = self.removed.get(&id).map(groups::RemovedNote::noun) else {
                    return false;
                };
                if let Some((active, modules)) = campaign {
                    self.reload_snapshot(active, modules);
                }
                let Some(removed) = self.removed.get(&id) else {
                    self.fail(format!(
                        "The {noun} did not come back: a note with its id or its path is in \
                         the campaign now."
                    ));
                    return false;
                };
                match removed.act.undo() {
                    Ok(()) => {
                        self.removed.remove(&id);
                        self.error = None;
                        if let Some((active, modules)) = campaign {
                            self.reload_snapshot(active, modules);
                        }
                        self.saved = true;
                        true
                    }
                    Err(error) => {
                        self.fail(format!("The {} did not come back: {error}", removed.noun()));
                        false
                    }
                }
            }
        }
    }

    fn encounter_undo_ready(&self) -> bool {
        self.discarded.is_some() && self.group_draft.is_none()
    }

    fn group_undo_ready(&self) -> bool {
        self.discarded_group.is_some() && self.draft.is_none()
    }

    fn creature_undo_ready(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            self.discarded_creature
                .as_ref()
                .is_some_and(|form| form.copy.as_ref().is_none_or(|copy| copy.belongs_to(draft)))
        })
    }

    pub fn clear_notice(&mut self) {}

    fn keep_ready(
        &mut self,
        id: Uuid,
        active: &Campaign,
        modules: &[Module],
    ) -> Result<(), String> {
        if let Some(reason) = self.plan_group_blocked() {
            return Err(reason.to_owned());
        }
        let changed = "This encounter changed. Reload from disk before keeping it in Ready.";
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let row = snapshot
            .templates
            .first_with_id(id)
            .filter(|row| !row.repeatable)
            .ok_or(changed)?;
        let mut draft = Draft::open(&active.path, &row.path)?;
        let before = draft.baseline.as_deref().ok_or(changed)?;
        if draft.id != id
            || row.seen != Some(splat_campaign::file_batch::Print::of(before.as_bytes()))
        {
            return Err(changed.to_owned());
        }
        draft.setup.repeatable = true;
        let act = draft
            .save_with(active, modules, self.snapshot.as_ref())
            .map_err(ActFault::into_text)?;
        let id = Removal(id);
        let kept = KeptReady {
            name: draft.name,
            path: draft.path,
            act,
        };
        self.duplicated.remove(&id);
        self.kept_ready.insert(id, kept);
        Self::record_kept(
            &mut self.removals,
            self.active.as_ref(),
            KeptResult::Ready(id),
        );
        self.refresh_after_write(active, modules);
        Ok(())
    }

    fn duplicate(&mut self, active: &Campaign, campaigns: &Campaigns, shown: &groups::Shown) {
        if self.draft_dirty() {
            self.fail(BLOCKED_BY_DRAFT.to_owned());
            return;
        }
        let made = (|| -> Result<(Removal, Duplicated), String> {
            let path = shown.path();
            let snapshot = self
                .snapshot
                .as_ref()
                .ok_or("Still reading this campaign.")?;
            let text = fs::read_to_string(note_path(&active.path, path)?)
                .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
            if !shown.matches(active, &text) {
                return Err("The note changed on disk. Nothing was copied.".into());
            }
            let source = Entry::parse(path, &text)?;
            let group = source.kind == "encounter_group";
            if !group && source.kind != "encounter" {
                return Err("This file is no longer an encounter or group.".into());
            }
            let folder = (if group {
                CombatFolder::Groups
            } else {
                CombatFolder::Encounters
            })
            .new_note_directory(active)?;
            let taken: BTreeSet<_> = snapshot
                .groups
                .iter()
                .map(|group| group.name.as_str())
                .collect();
            let base = format!("{} copy", source.name);
            for number in 1usize.. {
                let name = if number == 1 {
                    base.clone()
                } else {
                    format!("{base} {number}")
                };
                if snapshot.templates.named_count(&name) > 0 || taken.contains(name.as_str()) {
                    continue;
                }
                let new_path = format!("{folder}/{}.md", note_stem(&name)?);
                if note_path(&active.path, &new_path)?.exists() {
                    continue;
                }
                let (id, copy) =
                    splat_content_ui::content_workspace::fresh_copy(&text, &source, &name)?;
                let parsed = Entry::parse(&new_path, &copy)?;
                if parsed.id != id || parsed.name != name {
                    return Err("Splat could not give the copy its own id and name.".into());
                }
                #[allow(
                    clippy::disallowed_methods,
                    reason = "create the duplicate in a free file"
                )]
                match splat_content_ui::file_act::save_entry(&active.path, &new_path, None, &copy) {
                    Ok((_, wrote)) => {
                        return Ok((
                            Removal(id),
                            Duplicated {
                                group,
                                path: new_path,
                                made: wrote.into_act(),
                                name,
                                from: source.name.clone(),
                                groups_left: snapshot.groups.for_encounter(source.id).count(),
                            },
                        ));
                    }
                    Err(_) if note_path(&active.path, &new_path)?.exists() => continue,
                    Err(error) => return Err(error),
                }
            }
            Err("Splat could not name the copy.".into())
        })();
        match made {
            Ok((id, made)) => {
                let path = made.path.clone();
                let group = made.group;
                self.duplicated.insert(id, made);
                Self::record_kept(
                    &mut self.removals,
                    self.active.as_ref(),
                    KeptResult::Duplicated(id),
                );
                self.refresh_after_write(active, campaigns.modules());
                self.list_act(
                    if group {
                        ListAction::OpenGroup(path)
                    } else {
                        ListAction::Edit(path)
                    },
                    active,
                    campaigns,
                );
            }
            Err(error) => self.fail(error),
        }
    }

    fn undo_made_creature(
        &mut self,
        id: Removal,
        campaign: Option<(&Campaign, &[Module])>,
    ) -> bool {
        let (Some(made), Some((active, modules))) = (self.made_creatures.get(&id), campaign) else {
            return false;
        };
        let name = made.name.clone();
        let open = self
            .creature
            .as_ref()
            .is_some_and(|editor| editor.path == made.path);
        if open && self.creature_dirty() {
            self.fail(format!(
                "{name} has changes that are not saved. Save or discard them first."
            ));
            return false;
        }
        let named = |roster: &[Slot]| {
            roster
                .iter()
                .any(|slot| slot.creature.as_ref().is_some_and(|c| c.id == Some(id.0)))
        };
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| named(&draft.saved_setup.roster))
        {
            self.fail(format!(
                "{name} stays. The saved encounter uses it. Remove its row and save first."
            ));
            return false;
        }
        match made.undo(&active.path) {
            Ok(()) => {
                self.made_creatures.remove(&id);
                if open {
                    self.creature = None;
                }
                if let Some(draft) = self.draft.as_mut() {
                    draft
                        .setup
                        .roster
                        .retain(|slot| slot.creature.as_ref().is_none_or(|c| c.id != Some(id.0)));
                }
                self.refresh_after_write(active, modules);
                true
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    fn undo_duplicate(&mut self, id: Removal, campaign: Option<(&Campaign, &[Module])>) -> bool {
        let Some(made) = self.duplicated.get(&id) else {
            return false;
        };
        let (Some((active, modules)), Some(name)) = (campaign, Some(made.name.clone())) else {
            return false;
        };
        let open = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.path == made.path)
            || self
                .group_draft
                .as_ref()
                .is_some_and(|draft| draft.path() == made.path);
        if open && self.draft_dirty() {
            self.fail(format!(
                "{name} has changes that are not saved. Save or discard them first."
            ));
            return false;
        }
        if !made.group {
            let Some((snapshot, template)) = self.snapshot.as_ref().and_then(|snapshot| {
                snapshot
                    .templates
                    .first_with_id(id.0)
                    .filter(|template| template.path == made.path)
                    .map(|template| (snapshot, template))
            }) else {
                self.fail(format!(
                    "Reload {} to check its saved runs first.",
                    made.path
                ));
                return false;
            };
            if let Some(reason) =
                list::removal_blocked(&snapshot.templates, &self.runs_now(), template)
            {
                self.fail(format!("{name} stays. {reason}"));
                return false;
            }
        }
        match made.undo(&active.path) {
            Ok(()) => {
                self.duplicated.remove(&id);
                if open {
                    self.draft = None;
                    self.group_draft = None;
                }
                self.refresh_after_write(active, modules);
                true
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    fn remove_note(
        &mut self,
        active: &Campaign,
        campaigns: &Campaigns,
        shown: &groups::Shown,
        kind: &str,
    ) {
        match groups::RemovedNote::remove(active, shown, kind) {
            Ok(removed) => {
                let id = Removal(removed.id);
                self.removed.insert(id, removed);
                Self::record_kept(
                    &mut self.removals,
                    self.active.as_ref(),
                    KeptResult::Removed(id),
                );
                self.refresh_after_write(active, campaigns.modules());
            }
            Err(error) => self.fail(error),
        }
    }
    pub fn list_act(&mut self, action: ListAction, active: &Campaign, campaigns: &Campaigns) {
        self.clear_notice();
        match action {
            ListAction::BackToRun => self.go_to_run = Some(RunEntry::Return),
            ListAction::OpenGroup(path) => {
                self.open_group_file(&path, active, None);
            }
            ListAction::RemoveGroup(shown) => {
                self.remove_note(active, campaigns, &shown, "encounter_group");
            }
            ListAction::RemoveEncounter(shown) => {
                self.remove_note(active, campaigns, &shown, "encounter");
            }
            ListAction::Duplicate(shown) => self.duplicate(active, campaigns, &shown),
            ListAction::Resume(target) => match self.checked_run(&target, active) {
                Ok(_) => self.open_saved_run(&target.path, active),
                Err(why) => self.fail(why),
            },
            ListAction::ContinueFight(target) => match self.checked_run(&target, active) {
                Ok(_) => self.continue_saved_run(&target.path, active),
                Err(why) => self.fail(why),
            },
            ListAction::ReadHistory(path) => {
                if self
                    .history_read
                    .as_ref()
                    .is_some_and(|read| read.path == path)
                {
                    self.set_history_read(None);
                } else {
                    self.open_saved_run(&path, active);
                }
            }
            ListAction::Delete(target) => {
                if self.run.as_ref().and_then(|run| run.path()) == Some(&target.path) {
                    self.fail("Close this fight before deleting its save.".to_owned());
                    return;
                }
                match self
                    .checked_run(&target, active)
                    .and_then(crate::encounter_run::DeletedRun::delete)
                {
                    Ok(deleted) => {
                        self.deleted_run.record(deleted, None);
                        self.error = None;
                        self.read_runs_again(active);
                    }
                    Err(e) => self.fail(e),
                }
            }
            ListAction::KeepReady(id) => {
                if let Err(error) = self.keep_ready(id, active, campaigns.modules()) {
                    self.fail(error);
                }
            }
            ListAction::Edit(path) => match Draft::open(&active.path, &path) {
                Ok(d) => {
                    self.search.clear();
                    self.draft = Some(d);
                    self.from_session = None;
                    self.plan_on_save = false;
                    self.error = None;
                    self.message = None;
                }
                Err(e) => self.fail(e),
            },
            ListAction::Run(path) => self.run_path(&path, active, campaigns.modules()),
        }
    }

    fn open_run(&mut self, active: &Campaign, modules: &[Module]) {
        if let Some(error) = self.check_open_draft() {
            self.start_refused(error);
            return;
        }
        match self.start_run(active, modules) {
            Ok(run) => {
                if let Err(error) = self.close_ended_run(active) {
                    let fault = run.remove_untouched_setup(false);
                    self.fail(fault.map_or_else(|| error.clone(), |f| format!("{error} {f}")));
                    return;
                }
                self.install_run(run);
                self.go_to_run = Some(RunEntry::Open);
                self.error = None;
            }
            Err(ActFault::Refused { refusal, read }) => {
                let invalid = self.recheck_refusal(*read, refusal);
                self.start_refused(invalid);
            }
            Err(ActFault::Failed(words)) => self.act_failed(words),
        }
    }

    fn unread_rows(&self) -> Option<UnreadRows> {
        let no_names = BTreeMap::new();
        let names = self
            .snapshot
            .as_ref()
            .map(|snapshot| &snapshot.known_creature_names)
            .unwrap_or(&no_names);
        let draft = self.draft.as_ref()?;
        let faults = Entry::parse(&draft.path, &draft.source)
            .map(|entry| roster_faults(&entry, names))
            .unwrap_or_default();
        let notes = unread_notes(&draft.path, &draft.flags, &faults);
        let count = faults.len();
        (!notes.is_empty()).then(|| UnreadRows {
            notes,
            faults: count,
            path: draft.path.clone(),
        })
    }

    fn run_settings_footer<'f>(
        &mut self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        active: &Campaign,
    ) {
        let discarded = KeptOwner {
            root: active.path.clone(),
            kind: KeptResult::RulesDiscarded,
        };
        if self.discarded_rules.is_none() {
            self.kept.owner_changed(&discarded);
        }
        if self.settings.rules.is_empty()
            && let Some(shown) = self.kept.get(&discarded)
        {
            messages.kept(shown.outcome(frame, |_| options_discarded()));
        }
        self.made_rule_line(frame, messages, active);
        let snapshot = self.snapshot.as_ref();
        if snapshot
            .is_some_and(|snapshot| self.settings.rules.conflict(&snapshot.saved_options.rules))
        {
            messages.outcome(conflict_message(
                "A rule you changed was changed in Campaign.md too, after your edit.",
            ));
        }
        for e in [self.settings.rules_error.as_deref(), self.error_text()]
            .into_iter()
            .flatten()
        {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                e.to_owned(),
            )));
        }
    }

    fn runs_left_now(&mut self, active: &Campaign) -> Option<Result<Arc<RunsLeft>, String>> {
        let snapshot = self.snapshot.as_ref()?;
        let saved = &snapshot.saved_options.folder;
        let draft = &self.settings.folder(CombatFolder::Runs).draft;
        if draft.is_empty() {
            return None;
        }
        let words = draft.shown(saved).as_str();
        let key = (words.to_owned(), snapshot.runs_read.revision());
        if let Some((seen, result)) = &self.runs_left
            && seen == &key
        {
            return Some((**result).clone());
        }
        let result = (|| {
            let target = crate::encounter_settings::run_directory(words, active)?;
            if target.is_file() {
                return Err("Choose a folder for saved runs, not a file.".to_owned());
            }
            let Ok(source) = snapshot.runs_directory(active) else {
                return Ok(Arc::new(RunsLeft::default()));
            };
            if crate::encounter_settings::same_folder(&source, &target) {
                return Ok(Arc::new(RunsLeft::default()));
            }
            if let Some(fault) = &snapshot.runs_unread
                && !matches!(fault, crate::encounter_run::RunFolderFault::Missing(_))
            {
                return Err(fault.message());
            }
            if let Some(((_, revision), preview)) = &self.runs_left
                && *revision == key.1
                && let Ok(review) = &**preview
                && review.has_files()
            {
                return Ok(review.clone());
            }
            #[cfg(any(test, feature = "test-support"))]
            RUNS_LEFT_READS.with(|reads| reads.set(reads.get() + 1));
            Ok(Arc::new(RunsLeft::review(snapshot)))
        })();
        self.runs_left = Some((key, design::memo::Revised::new(result.clone())));
        Some(result)
    }

    fn folder_messages<'f>(
        &mut self,
        kind: CombatFolder,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        active: &Campaign,
        (run_open, draft_open): (bool, bool),
    ) {
        let discarded = KeptOwner {
            root: active.path.clone(),
            kind: KeptResult::FolderDiscarded(kind),
        };
        if !self.settings.folder(kind).discarded() {
            self.kept.owner_changed(&discarded);
        }
        if self.settings.folder(kind).draft.is_empty()
            && let Some(shown) = self.kept.get(&discarded)
        {
            messages.kept(shown.outcome(frame, |_| folder_discarded(kind)));
        }
        let left = if kind == CombatFolder::Runs {
            self.runs_left_now(active)
        } else {
            None
        };
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let value = kind.value(&snapshot.saved_options);
        let saved = value.as_str();
        let folder = self.settings.folder(kind);
        if let Some(Err(problem)) = &left {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                problem.clone(),
            )));
        }
        if let Some(Ok(left)) = &left
            && left.has_files()
        {
            let mut words = left.single.clone().unwrap_or_else(|| {
                format!(
                    "{} in {saved}. {} {} unfinished.",
                    design::count(left.files, "saved run", "saved runs"),
                    left.unfinished,
                    if left.unfinished == 1 { "is" } else { "are" }
                )
            });
            match left.unread {
                0 => (),
                1 => {
                    words.push_str(" Splat cannot read 1, so whether it is unfinished is unknown.")
                }
                n => words.push_str(&format!(
                    " Splat cannot read {n}, so whether they are unfinished is unknown."
                )),
            }
            if left.foreign > 0 {
                words.push_str(&format!(
                    " Other campaigns own {}.",
                    design::count(left.foreign, "file", "files")
                ));
            }
            if left.foreign + left.unread > 0 {
                words.push_str(" These files stay here.");
            }
            if left.duplicate {
                words.push_str(" Resolve duplicate run IDs before moving runs.");
            } else if left.files > 0 {
                words.push_str(
                    " Move runs and save transfers this campaign’s runs. You cannot undo a move.",
                );
            }
            words.push_str(&format!(
                " Save without moving leaves all files in {saved}. Splat will no longer list them."
            ));
            let mut warning = design::outcome::FaultMessage::new(&EncounterFault::RunsLeft(words));
            if !run_open
                && !draft_open
                && !folder.draft.conflict(value)
                && let Some((_, preview)) = &self.runs_left
            {
                let revision = preview.revision();
                if left.files > 0 && !left.duplicate {
                    warning = warning.choice(design::outcome::Choice::new(
                        design::outcome::MessageChoice::Choice("Move runs and save"),
                        FooterPress::MoveRuns(revision),
                    ));
                }
                warning = warning.choice(design::outcome::Choice::new(
                    design::outcome::MessageChoice::Choice("Save without moving"),
                    FooterPress::SaveWithoutMoving(revision),
                ));
            }
            messages.outcome(warning);
        }
        if folder.draft.is_empty()
            && let Some(problem) = value.problem()
        {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                problem.to_owned(),
            )));
        }
        if folder.draft.conflict(value) {
            let current = if saved.trim().is_empty() {
                "The file has no valid folder name.".to_owned()
            } else {
                format!("The file now names {saved}.")
            };
            messages.outcome(conflict_message(&format!(
                "{} changed in Campaign.md after your edit. {current}",
                kind.label()
            )));
        }
        if let Some(e) = folder.message() {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                e.to_owned(),
            )));
        }
    }
}

#[derive(Default)]
struct RunsLeft {
    files: usize,
    unfinished: usize,
    unread: usize,
    foreign: usize,
    duplicate: bool,
    single: Option<String>,
    reviewed: crate::encounter_settings::ReviewedRuns,
}

impl RunsLeft {
    fn has_files(&self) -> bool {
        self.files + self.unread + self.foreign > 0
    }

    fn review(snapshot: &Snapshot) -> Self {
        let mut left = Self::default();
        for row in snapshot.runs.iter() {
            let print = snapshot
                .runs
                .observed_file(&row.path)
                .and_then(|file| file.print);
            left.reviewed.record(row.path.clone(), print);
            if print.is_none() {
                left.unread += 1;
                continue;
            }
            left.files += 1;
            if row.standing == crate::encounter_run::Standing::Unfinished {
                left.unfinished += 1;
            }
            if snapshot.runs.len() == 1 && snapshot.unread_files.is_empty() {
                let state = row.label.split(" · Last: ").next().unwrap_or(&row.label);
                left.single = Some(format!("{} ({state}).", row.encounter));
            }
            left.duplicate |= row
                .id
                .is_some_and(|id| snapshot.runs.with_id(id).nth(1).is_some());
        }
        for file in snapshot.unread_files.values() {
            if file.cause == crate::encounter_run::UnreadCause::NotAFile {
                continue;
            }
            left.reviewed.record(file.path.to_path_buf(), None);
            match file.cause {
                crate::encounter_run::UnreadCause::Foreign => left.foreign += 1,
                _ => left.unread += 1,
            }
        }
        left
    }
}

type Preview = (
    RunsLeftKey,
    design::memo::Revised<Result<Arc<RunsLeft>, String>>,
);
type RunsLeftKey = (String, crate::design::memo::Revision);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static RUNS_LEFT_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn runs_left_reads() -> usize {
    RUNS_LEFT_READS.with(std::cell::Cell::get)
}

fn conflict_message(words: &str) -> design::outcome::FaultMessage<FooterPress> {
    design::outcome::FaultMessage::new(&EncounterFault::FileWarning(words.to_owned())).choice(
        design::outcome::Choice::new(
            design::outcome::MessageChoice::Choice("Keep my changes"),
            FooterPress::KeepMine,
        ),
    )
}

const CHOOSE_CONFLICT: &str = "Keep your changes below, or discard them.";

const CHOOSE_MOVE: &str = "Choose below to move the runs or not.";

fn rule_choices(snapshot: &Snapshot, campaign: Uuid) -> Vec<(String, String)> {
    snapshot
        .catalogue
        .entries
        .get(&campaign)
        .into_iter()
        .flat_map(|item| &item.entry.flags)
        .filter(|flag| flag.kind == splat::content::layout::FlagKind::RuleChoice)
        .map(|flag| (flag.line.to_string(), flag.message.clone()))
        .collect()
}

impl Encounters {
    fn made_rule_line<'f>(
        &mut self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        active: &Campaign,
    ) {
        let made = KeptOwner {
            root: active.path.clone(),
            kind: KeptResult::HouseRuleMade,
        };
        if self.made_rule.is_none() {
            self.kept.owner_changed(&made);
        }
        if let Some(shown) = self.kept.get(&made) {
            messages.kept(shown.outcome(frame, |_| self.made_rule_outcome()));
        }
    }

    fn made_rule_outcome(&self) -> design::outcome::KeptOutcome<FooterPress> {
        use design::outcome::{FileLine, KeptOutcome, Notice, UndoStep, Verb};
        let name = self
            .made_rule
            .as_ref()
            .map_or_else(String::new, |made| made.entry.name.clone());
        let mut notice = Notice::new(crate::sentence!("Made {} and put it in play.", name));
        if let (Some(made), Some(active)) = (&self.made_rule, &self.active) {
            notice = notice
                .choice(design::outcome::Choice::new(
                    design::outcome::MessageChoice::Choice("Edit rule"),
                    FooterPress::EditHouseRule,
                ))
                .file(FileLine::new(&active.path, made.file_name()).edit().show());
        }
        KeptOutcome::Notice(
            notice,
            UndoStep::of(Verb::Add, "house rule note").pressed_as(FooterPress::Undo),
        )
    }

    pub(crate) fn house_rule_made(&mut self, made: crate::encounter_settings::MadeRule) {
        self.made_rule = Some(made);
        self.stamp_kept(KeptResult::HouseRuleMade);
    }
}

fn folder_discarded(kind: CombatFolder) -> design::outcome::KeptOutcome<FooterPress> {
    design::outcome::KeptOutcome::Notice(
        design::outcome::Notice::new(design::outcome::discarded_draft(kind.label())),
        design::outcome::UndoStep::of(design::outcome::Verb::Discard, kind.label().to_lowercase())
            .pressed_as(FooterPress::Undo),
    )
}

fn options_discarded() -> design::outcome::KeptOutcome<FooterPress> {
    design::outcome::KeptOutcome::Notice(
        design::outcome::Notice::new(crate::sentence!("Discarded the run settings draft.")),
        design::outcome::UndoStep::of(design::outcome::Verb::Discard, "Run settings")
            .pressed_as(FooterPress::Undo),
    )
}

#[path = "encounters/list.rs"]
mod list;

fn roster_detail(detail: &str) -> String {
    let parts: Vec<_> = detail.split(" · ").collect();
    let mut result = Vec::new();
    for stat in ["CR ", "XP "] {
        if let Some(part) = parts.iter().find(|p| p.starts_with(stat)) {
            result.push((*part).to_owned());
        }
    }
    if let Some(hp) = parts.iter().find(|p| p.starts_with("HP ")) {
        let mut hp = (*hp).to_owned();
        if let Some(temp) = parts.iter().find_map(|p| p.strip_prefix("Temp ")) {
            hp.push_str(&format!(" {} +{temp}", icons::TEMP_HP));
        }
        result.push(hp);
    }
    if let Some(ac) = parts.iter().find(|p| p.starts_with("AC ")) {
        result.push((*ac).to_owned());
    }
    result.extend(
        parts
            .iter()
            .filter(|p| {
                !p.starts_with("CR ")
                    && !p.starts_with("XP ")
                    && !p.starts_with("HP ")
                    && !p.starts_with("AC ")
                    && !p.starts_with("Temp ")
            })
            .map(|p| (*p).to_owned()),
    );
    result.join(" · ")
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::encounters::model::Roster;

    pub(super) fn editor_with_draft(active: &Campaign, draft: Draft) -> Encounters {
        Encounters {
            active: Some(active.clone()),
            draft: Some(draft),
            ..Default::default()
        }
    }

    pub(super) fn loaded_editor(active: &Campaign, draft: Draft) -> Encounters {
        Encounters {
            snapshot: Some(Snapshot::load(active, &[]).unwrap()),
            ..editor_with_draft(active, draft)
        }
    }

    #[test]
    fn a_read_made_now_ends_the_older_read_in_flight() {
        let (dir, active) = temp_campaign(campaign);
        let older = Snapshot::load(&active, &[]);
        creature(dir.path(), "Mist Rider", false);
        let (reading, tx) = reading::Reading::by_hand(&active, &[]);
        let mut encounters = Encounters {
            reading,
            ..Default::default()
        };
        encounters.refresh_now(&active, &[]);
        assert!(!encounters.busy(), "the older read no longer counts");
        assert!(
            tx.send(older).is_err(),
            "nothing takes the older read's result"
        );
        assert!(
            encounters
                .snapshot
                .as_ref()
                .is_some_and(|s| s.creatures.iter().any(|c| c.name == "Mist Rider")),
            "the read made now is the one kept"
        );
    }

    struct Page {
        page: Encounters,
        campaigns: crate::campaigns::Campaigns,
        ctx: StateContext,
        _settings: tempfile::TempDir,
    }

    impl Page {
        fn on(active: &Campaign) -> Self {
            let settings = tempfile::tempdir().unwrap();
            let mut campaigns =
                crate::campaigns::Campaigns::at(settings.path().join("settings.json"));
            campaigns.open_for_test(active);
            let mut held = Self {
                page: Encounters::default(),
                campaigns,
                ctx: StateContext::new(),
                _settings: settings,
            };
            held.settle();
            assert!(held.page.snapshot.is_some(), "the first read landed");
            held
        }
        fn poll(&mut self) {
            self.page.poll(&self.ctx, &self.campaigns);
        }
        fn settle(&mut self) {
            for _ in 0..5 {
                self.poll();
                if !self.page.busy() {
                    return;
                }
                self.page.wait_for_load();
            }
            self.poll();
            assert!(!self.page.busy(), "the reads ended");
        }
        fn hold_a_read(&mut self) {
            self.page.hold_reads = true;
            self.page.want_refresh();
            self.poll();
            assert!(self.page.busy(), "the read is in flight");
            self.page.wait_for_load();
        }
        fn release(&mut self) {
            self.page.hold_reads = false;
            self.poll();
        }
        fn standing(&self, id: Uuid) -> Option<crate::encounter_run::Standing> {
            self.page
                .saved_runs()
                .iter()
                .find(|run| run.id == Some(id))
                .map(|run| run.standing)
        }
    }

    fn paused_run(active: &Campaign, name: &str) -> (std::path::PathBuf, Uuid) {
        let mut draft = Draft::new();
        draft.name = name.into();
        draft.add(
            stat_creature(&active.path, &format!("Wolf of {name}"), 20),
            false,
        );
        draft.save(active, &[]).unwrap();
        let editor = editor_with_draft(active, draft);
        let mut run = editor.start_run(active, &[]).unwrap();
        for index in 0..run.state().participants.len() {
            run.apply(crate::encounter_run::Command::Initiative(index, Some(10)))
                .unwrap();
        }
        run.apply(crate::encounter_run::Command::Begin).unwrap();
        run.save().unwrap();
        (run.path().unwrap().to_owned(), run.id())
    }

    #[test]
    fn one_changed_save_updates_its_claimants_and_original() {
        use crate::encounter_run::folder_work;
        use std::time::{Duration, SystemTime};

        let (_dir, active) = temp_campaign(campaign);
        let (path, _) = paused_run(&active, "Wolf den");
        let directory = path.parent().unwrap();
        let mut saved = splat_campaign::encounter_run::read_saved(&path, active.id).unwrap();
        for n in 1..=2000 {
            saved.id = Uuid::from_u128(n);
            fs::write(
                directory.join(format!("{n}.json")),
                serde_json::to_vec(&saved).unwrap(),
            )
            .unwrap();
        }
        let snapshot = Snapshot::roster(&active, &[]).unwrap();
        snapshot
            .run_index
            .files()
            .refresh(
                directory,
                active.id,
                SystemTime::now() + Duration::from_secs(60),
            )
            .unwrap();
        let mut page = Encounters {
            active: Some(active.clone()),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        page.read_runs_again(&active);
        let old = page.saved_runs();
        let changed = directory.join("2000.json");
        let twin = directory.join("1.json");
        let original = directory.join("2.json");
        saved.id = Uuid::from_u128(1);
        saved.recovery.closed_order = 5000;
        saved.recovery.copied_from = Some(Uuid::from_u128(2));
        saved.recovery.copy_number = 1;
        fs::write(&changed, serde_json::to_vec(&saved).unwrap()).unwrap();
        let before = folder_work();
        page.read_runs_again(&active);
        let rows = page.saved_runs();
        let after = folder_work();
        let work: [usize; 4] = std::array::from_fn(|i| after[i] - before[i]);
        assert_eq!(work, [1, 2001, 1, 1], "one replacement in a warm folder");
        assert_eq!(
            page.paused_run().unwrap().path,
            changed,
            "the latest close comes first"
        );
        assert_eq!(
            rows.with_id(saved.id).count(),
            2,
            "both claims reach the plan"
        );
        assert!(
            rows.at(&twin)
                .unwrap()
                .label
                .starts_with("Duplicate identity:"),
            "the unchanged claimant has a warning"
        );
        assert!(
            rows.at(&original)
                .unwrap()
                .label
                .starts_with("Changed on disk · "),
            "the original names the conflict"
        );
        assert_eq!(
            rows.observed_file(&changed).unwrap().id,
            Some(saved.id),
            "the observation changes with the row"
        );
        assert_eq!(
            old.resolve(directory, Uuid::from_u128(2000)).unwrap(),
            changed,
            "the previous plan keeps its revision"
        );

        fs::remove_file(&changed).unwrap();
        page.read_runs_again(&active);
        let remaining = page.saved_runs();
        assert_eq!(
            remaining.at(&twin).unwrap().label,
            old.at(&twin).unwrap().label,
            "the last duplicate is gone"
        );
        assert_eq!(
            remaining.at(&original).unwrap().label,
            old.at(&original).unwrap().label,
            "the last recovery copy is gone"
        );
        assert!(
            remaining.observed_file(&changed).is_none(),
            "the removed path has no observation"
        );
    }

    #[test]
    fn roster_at_scale_reuses_the_same_read_without_listing_history() {
        let (_dir, active) = temp_campaign(campaign);
        let mut draft = Draft::new();
        draft.name = "Guard duty".into();
        draft.add(stat_creature(&active.path, "Guard", 12), false);
        let mut catalogue = Catalogue::load(&[], Some(&active)).unwrap();
        let model = catalogue
            .entries
            .values()
            .find(|entry| !entry.private)
            .unwrap()
            .clone();
        let edited = Arc::make_mut(&mut catalogue);
        for at in 0..100_000 {
            let id = Uuid::from_u128((1 << 112) + at);
            let mut entry = model.clone();
            entry.entry.id = id;
            entry.entry.name = format!("Marker {at}");
            entry.entry.path = format!("Entries/Marker {at}.md");
            entry.entry.key = Some(format!("marker-{at}"));
            edited.entries.insert(id, entry);
        }
        let document = || CampaignDocument::load(&active).unwrap();
        let snapshot = Snapshot::from_catalogue(&active, document(), catalogue.clone()).unwrap();
        let basis = reading::Basis::begin(reading::Inputs {
            campaign: &active,
            modules: &[],
        });
        let checked = draft
            .check_roster(&active, Some(&snapshot), basis, document(), catalogue)
            .unwrap();
        assert!(
            matches!(checked, CheckedRoster::Current(_)),
            "one participant reuses the 100000-entry roster"
        );
    }

    #[test]
    fn folder_move_requires_the_reviewed_campaign_files() {
        let (_dir, active) = temp_campaign(campaign);
        let (path, id) = paused_run(&active, "Bridge");
        let source = path.parent().unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut other = splat_campaign::encounter_run::read_saved(&path, active.id).unwrap();
        other.campaign = Uuid::new_v4();
        let foreign = serde_json::to_vec(&other).unwrap();
        fs::write(source.join("other.json"), &foreign).unwrap();
        fs::write(source.join("settings.json"), b"{}").unwrap();
        let mut page = Page::on(&active);
        page.page.open_saved_run(&path, &active);
        assert_eq!(
            page.page.make_house_rule_blocked(),
            Some("Pause the fight first. Making a note also puts its rule in play."),
            "Pause before adding a rule"
        );
        assert_eq!(
            page.page.run_row(&active).unwrap().state.save_blocked(),
            Some("Pause the fight to save run settings."),
            "live fight names Pause"
        );
        page.page
            .run_mut()
            .unwrap()
            .apply(crate::encounter_run::Command::End("Won".into()))
            .unwrap();
        assert_eq!(
            page.page.make_house_rule_blocked(),
            Some("Close the fight first. Making a note also puts its rule in play."),
            "Close before adding a rule"
        );
        assert_eq!(
            page.page.run_row(&active).unwrap().state.save_blocked(),
            Some("Close the fight to save run settings."),
            "ended fight names Close"
        );
        page.page.close_shown_run(&active, false);
        page.page.set_folder(CombatFolder::Runs, "Moved");
        let press = |page: &mut Page| {
            page.page
                .folder_lines(CombatFolder::Runs, &active)
                .into_iter()
                .find_map(|line| {
                    let at = line
                        .choices
                        .iter()
                        .position(|choice| choice.words == "Move runs and save")?;
                    line.press_choice(at)
                })
                .expect("move choice")
        };
        let act = |page: &mut Page, press| {
            page.page
                .folder_press(CombatFolder::Runs, &active, &page.campaigns, press);
        };
        let stale = press(&mut page);
        page.page.set_folder(CombatFolder::Runs, "Changed target");
        let _current = press(&mut page);
        act(&mut page, stale);
        assert!(
            page.page.folder_unsaved(CombatFolder::Runs),
            "a stale choice cannot approve a new destination"
        );
        page.page.set_folder(CombatFolder::Runs, "Moved");
        let first = press(&mut page);
        let ended = fs::read(&path).unwrap();
        let twin = source.join("late.json");
        fs::write(&twin, &bytes).unwrap();
        act(&mut page, first);
        assert!(
            page.page.folder_unsaved(CombatFolder::Runs),
            "a late file requires another review"
        );
        assert!(
            page.page.saved_runs().resolve(source, id).is_err(),
            "a duplicate has no winner"
        );
        assert_eq!(fs::read(&path).ok(), Some(ended), "keep the ended fight");
        assert_eq!(
            fs::read(&twin).ok(),
            Some(bytes.clone()),
            "keep the paused twin"
        );
        let lines = page.page.folder_lines(CombatFolder::Runs, &active);
        assert!(
            lines
                .iter()
                .any(|line| line.words.contains("Resolve duplicate run IDs")),
            "explain the duplicate"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.words.contains("Other campaigns own 1 file")),
            "identify the foreign save"
        );
        fs::remove_file(&twin).unwrap();
        page.page.read_runs_again(&active);
        let changed = press(&mut page);
        fs::write(source.join("settings.json"), &bytes).unwrap();
        act(&mut page, changed);
        assert!(
            page.page.folder_unsaved(CombatFolder::Runs),
            "an unknown now claims this run"
        );
        fs::write(source.join("settings.json"), b"{}").unwrap();
        page.page.read_runs_again(&active);
        let second = press(&mut page);
        other.campaign = active.id;
        other.name = "Changed".into();
        fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
        act(&mut page, second);
        assert!(
            page.page.folder_unsaved(CombatFolder::Runs),
            "a replaced save requires another review"
        );
        let third = press(&mut page);
        act(&mut page, third);
        let moved = active.path.join("Moved").join(path.file_name().unwrap());
        assert_eq!(
            fs::read(moved).ok(),
            Some(serde_json::to_vec(&other).unwrap()),
            "move the verified save"
        );
        assert!(!path.exists(), "remove the unchanged original");
        assert_eq!(
            fs::read(source.join("other.json")).ok(),
            Some(foreign),
            "keep foreign saves"
        );
        assert_eq!(
            fs::read(source.join("settings.json")).ok(),
            Some(b"{}".to_vec()),
            "keep unknown files"
        );
    }

    #[test]
    fn a_bad_run_folder_leaves_the_other_settings_available() {
        let (_dir, active) = temp_campaign(campaign);
        let manifest = active.path.join("Campaign.md");
        let text = fs::read_to_string(&manifest).unwrap().replacen(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_run_folder: ../Runs",
            1,
        );
        fs::write(&manifest, text).unwrap();
        let mut page = Encounters {
            active: Some(active.clone()),
            ..Default::default()
        };
        page.refresh_now(&active, &[]);
        assert_eq!(
            page.folder(CombatFolder::Runs),
            Some("../Runs"),
            "retain the saved path for repair"
        );
        assert_eq!(
            page.folder(CombatFolder::Groups),
            Some("Encounter Groups"),
            "groups still load"
        );
        page.set_folder(CombatFolder::Runs, "");
        assert_eq!(
            page.runs_left_now(&active).unwrap().err().as_deref(),
            Some("Enter a run folder."),
            "a blank destination needs a name"
        );
        page.set_folder(CombatFolder::Runs, "Fights");
        page.save_folder(CombatFolder::Runs, &active);
        let mut page = Encounters {
            active: Some(active.clone()),
            ..Default::default()
        };
        page.refresh_now(&active, &[]);
        assert_eq!(
            page.folder(CombatFolder::Runs),
            Some("Fights"),
            "repair without opening an invalid source"
        );
        page.set_folder(CombatFolder::Runs, "../Runs");
        assert_eq!(
            page.runs_left_now(&active).unwrap().err().as_deref(),
            Some("Run folders cannot contain “..”."),
            "identify a bad destination"
        );
    }

    #[test]
    fn an_older_read_never_lands_after_a_newer_state() {
        use crate::encounter_run::{Command, Standing};
        let (dir, active) = temp_campaign(campaign);
        let mut draft = Draft::new();
        draft.name = "Ambush".into();
        let wolf = stat_creature(dir.path(), "Wolf", 20);
        draft.add(wolf, false);
        draft.save(&active, &[]).unwrap();
        let path = draft.path.clone();
        let mut held = Page::on(&active);
        let mut open = Draft::open(&active.path, &path).unwrap();
        open.name = "Ambush at Dawn".into();
        held.page.draft = Some(open);
        held.hold_a_read();
        held.page.save_draft(&StateContext::new(), &active, &[]);
        assert!(held.page.saved, "the draft saved");
        held.release();
        assert_eq!(
            held.page
                .plan_kept()
                .fights
                .iter()
                .map(|fight| fight.name.as_str())
                .collect::<Vec<_>>(),
            ["Ambush at Dawn"],
            "the read begun before the save does not put the old name back"
        );
        held.settle();
        assert_eq!(
            held.page
                .plan_kept()
                .fights
                .iter()
                .map(|fight| fight.name.as_str())
                .collect::<Vec<_>>(),
            ["Ambush at Dawn"]
        );

        held.page.new_from_plan(None);
        let draft = held.page.draft.as_mut().unwrap();
        draft.name = "Bridge".into();
        draft.add(wolf, false);
        held.page.save_draft(&StateContext::new(), &active, &[]);
        assert!(
            held.page.saved_for_plan.as_ref().is_some_and(Result::is_ok)
                && held.page.saved_names().iter().any(|name| name == "Bridge")
                && !held.page.draft_dirty(),
            "saving an encounter updates its snapshot and plan link"
        );

        let (_dir, active) = temp_campaign(campaign);
        let (path, id) = paused_run(&active, "Wolf den");
        let mut held = Page::on(&active);
        held.page.snapshot = None;
        held.page.restore_run(&path, &active);
        held.hold_a_read();
        let run = held.page.run.as_mut().unwrap();
        run.apply(Command::End("Won".into())).unwrap();
        run.autosave();
        held.page.close_shown_run(&active, false);
        held.release();
        assert_ne!(
            held.standing(id),
            Some(Standing::Unfinished),
            "the read begun before the close does not offer Resume"
        );
        held.settle();
        assert_eq!(
            held.standing(id),
            Some(Standing::Ended),
            "the replacement read"
        );

        let (_dir, active) = temp_campaign(campaign);
        let (path, id) = paused_run(&active, "Wolf den");
        let unfinished = fs::read(&path).unwrap();
        let ended = {
            let mut other = crate::encounter_run::Run::open(&path, active.id).unwrap();
            other.apply(Command::End("Won".into())).unwrap();
            other.save().unwrap();
            fs::read(&path).unwrap()
        };
        fs::write(&path, &unfinished).unwrap();
        let mut held = Page::on(&active);
        held.page.restore_run(&path, &active);
        held.hold_a_read();
        fs::write(&path, &ended).unwrap();
        let run = held.page.run.as_mut().unwrap();
        run.hurt_for_test(0, 1, "Prone");
        run.autosave();
        assert!(
            run.has_disk_conflict(),
            "the open run meets the synced file"
        );
        let before_copy = crate::encounter_run::folder_work();
        run.save_as_new_run().unwrap();
        held.release();
        assert_ne!(
            held.standing(id),
            Some(Standing::Unfinished),
            "the original, ended on disk, is not offered to Resume"
        );
        held.settle();
        assert_eq!(held.standing(id), Some(Standing::Ended));
        assert_eq!(
            crate::encounter_run::folder_work()[0] - before_copy[0],
            1,
            "copy checks the folder only once"
        );

        let (_dir, active) = temp_campaign(campaign);
        let (path, _) = paused_run(&active, "Wolf den");
        let mut held = Page::on(&active);
        held.page.restore_run(&path, &active);
        held.page.hold_reads = true;
        held.page.gate_reads = true;
        held.page.want_refresh();
        held.poll();
        assert!(held.page.busy(), "the read is in flight");
        let run = held.page.run.as_mut().unwrap();
        run.apply(Command::Damage(0, 1)).unwrap();
        run.autosave();
        assert!(!run.has_disk_conflict(), "the open run saved");
        held.page.wait_for_load();
        held.page.gate_reads = false;
        held.release();
        assert!(
            !held.page.busy(),
            "the open run's own save holds no read back"
        );
        held.settle();
        let listed = held.page.saved_runs_revision();
        let run = held.page.run.as_mut().unwrap();
        run.apply(Command::Damage(0, 1)).unwrap();
        run.autosave();
        held.poll();
        assert_eq!(
            held.page.saved_runs_revision(),
            listed,
            "the open run's own save does not read the runs again"
        );

        let (dir, active) = temp_campaign(campaign);
        let mut held = Page::on(&active);
        held.hold_a_read();
        let session = crate::library::note_text("Session 1", "session", None);
        crate::file_batch::apply(&[crate::file_batch::Change::text(
            dir.path().join("Sessions/Session 1.md"),
            None,
            Some(&session),
        )])
        .done()
        .unwrap();
        held.release();
        assert!(
            !held.page.busy(),
            "the read lands: a session note is not the list's"
        );
        let note = crate::library::note_text("Dune Strider", "creature", None)
            .replace("| Hit Points |  |", "| Hit Points | 1 |")
            .replace("| Armor Class |  |", "| Armor Class | 10 |");
        crate::file_batch::apply(&[crate::file_batch::Change::text(
            dir.path().join("Dune Strider.md"),
            None,
            Some(&note),
        )])
        .done()
        .unwrap();
        held.poll();
        assert!(held.page.busy(), "the idle page reads again");
        held.settle();
        assert!(
            held.page
                .snapshot
                .as_ref()
                .is_some_and(|s| s.creatures.iter().any(|c| c.name == "Dune Strider")),
            "the creature saved while idle is listed"
        );

        let package = tempfile::tempdir().unwrap();
        let module = crate::persistence::Module {
            id: Uuid::new_v4(),
            name: "Shore beasts".into(),
            path: package.path().to_path_buf(),
        };
        held.hold_a_read();
        held.campaigns.register_module(module.clone()).unwrap();
        held.release();
        assert!(
            held.page.busy(),
            "the read begun before the package was registered is dropped and read again"
        );
        held.settle();
        held.campaigns.unregister_module(&module).unwrap();
        held.poll();
        assert!(
            held.page.busy(),
            "the idle page reads again when its packages changed"
        );
        held.settle();

        let (_dir, active) = temp_campaign(campaign);
        let (path, id) = paused_run(&active, "Wolf den");
        let (other, _) = paused_run(&active, "The gate");
        let mut held = Page::on(&active);
        let target = held.page.saved_files().at(&path).unwrap().target();
        let original = std::fs::read(&path).unwrap();
        let twin = path.with_file_name("sync copy.json");
        std::fs::write(&twin, &original).unwrap();
        held.page
            .list_act(ListAction::Delete(target.clone()), &active, &held.campaigns);
        assert!(
            held.page
                .take_refusal()
                .unwrap_or_default()
                .contains("Several files"),
            "a late duplicate refuses deletion in Encounters"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "keep the displayed file"
        );
        std::fs::remove_file(twin).unwrap();
        held.page
            .list_act(ListAction::Delete(target), &active, &held.campaigns);
        assert!(!path.exists(), "the save is deleted");
        let other_target = held.page.saved_files().at(&other).unwrap().target();
        held.page
            .list_act(ListAction::Delete(other_target), &active, &held.campaigns);
        held.hold_a_read();
        let ticket = held
            .page
            .deleted_run
            .ticket(&path)
            .expect("another deletion keeps the first Undo");
        held.page.deleted_run.undo(ticket).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "Undo restores the first file exactly"
        );
        assert!(!other.exists(), "Undo leaves the other run deleted");
        held.page.read_runs_again(&active);
        assert_eq!(
            held.standing(id),
            Some(Standing::Unfinished),
            "Undo lists it"
        );
        held.release();
        assert_eq!(
            held.standing(id),
            Some(Standing::Unfinished),
            "the read begun while it was deleted does not hide it"
        );
        held.settle();
        assert_eq!(held.standing(id), Some(Standing::Unfinished));
        let text = fs::read_to_string(&path).unwrap();
        crate::file_batch::apply(&[crate::file_batch::Change::text(
            path.clone(),
            Some(&text),
            None,
        )])
        .done()
        .unwrap();
        held.poll();
        assert_eq!(
            held.standing(id),
            None,
            "the list follows a change Splat made in the run folder"
        );

        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = campaign(a.path());
        let second = Campaign {
            dndbeyond_campaign_id: None,
            ..campaign(b.path())
        };
        creature(a.path(), "Ash Wight", false);
        let mut held = Page::on(&first);
        held.hold_a_read();
        held.campaigns.open_for_test(&second);
        held.release();
        let of_a = |held: &Page| {
            held.page.snapshot.as_ref().is_some_and(|snapshot| {
                snapshot
                    .creatures
                    .iter()
                    .any(|creature| creature.name == "Ash Wight")
            })
        };
        assert!(!of_a(&held), "the read of A does not land in B");
        held.settle();
        assert!(
            !of_a(&held) && held.page.snapshot.is_some(),
            "B's own list lands"
        );

        let dir = tempfile::tempdir().unwrap();
        let linked = campaign(dir.path());
        creature(dir.path(), "Iselle Marrowind", true);
        let local = Campaign {
            dndbeyond_campaign_id: None,
            ..linked.clone()
        };
        let mut held = Page::on(&linked);
        let (reading, tx) = reading::Reading::by_hand(&local, &[]);
        held.page.reading = reading;
        tx.send(Snapshot::load(&local, &[])).unwrap();
        held.page.snapshot = None;
        held.poll();
        assert!(
            held.page.snapshot.is_none(),
            "the read begun before the link is dropped"
        );
        held.settle();
        let party = held.page.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot
                .creatures
                .iter()
                .any(|creature| creature.name == "Iselle Marrowind" && creature.party)
        });
        assert!(party, "the replacement read knows the linked party");

        let (dir, active) = temp_campaign(campaign);
        let mut held = Page::on(&active);
        held.hold_a_read();
        let sheet = {
            let text = crate::library::note_text("Brannoc Vell", "creature", None)
                .replace("| Hit Points |  |", "| Hit Points | 9 |")
                .replace("| Armor Class |  |", "| Armor Class | 12 |");
            patch_fields(
                &text,
                &[(
                    "splat_external",
                    Some(yaml("{provider: dndbeyond, campaign_id: '123'}")),
                )],
            )
            .unwrap()
        };
        let note = dir.path().join("Brannoc Vell.md");
        std::thread::spawn(move || {
            crate::file_batch::apply(&[crate::file_batch::Change::text(note, None, Some(&sheet))])
        })
        .join()
        .unwrap()
        .done()
        .unwrap();
        held.release();
        held.settle();
        held.page.new_encounter();
        let brannoc = held.page.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .creatures
                .iter()
                .find(|creature| creature.name == "Brannoc Vell" && creature.party)
                .map(|creature| creature.id)
        });
        let roster: Vec<Option<Uuid>> = held
            .page
            .draft
            .as_ref()
            .unwrap()
            .setup
            .roster
            .iter()
            .map(|slot| slot.creature.as_ref().and_then(|reference| reference.id))
            .collect();
        assert!(
            brannoc.is_some() && roster.contains(&brannoc),
            "the new encounter's party has the sheet saved while the read was in flight"
        );

        let (_dir, active) = temp_campaign(campaign);
        let (path, id) = paused_run(&active, "Wolf den");
        let (other_path, other) = paused_run(&active, "Second wave");
        let mut held = Page::on(&active);
        held.page.restore_run(&path, &active);
        let theirs = fs::read(&other_path).unwrap();
        fs::remove_file(&other_path).unwrap();
        fs::write(&path, &theirs).unwrap();
        held.hold_a_read();
        let run = held.page.run.as_mut().unwrap();
        run.hurt_for_test(0, 1, "Prone");
        run.autosave();
        assert!(
            run.has_disk_conflict(),
            "the open run meets the other fight in its file"
        );
        run.keep_this_run().unwrap();
        held.release();
        held.settle();
        let at_path: Vec<_> = held
            .page
            .saved_runs()
            .iter()
            .filter(|run| run.path == path)
            .map(|run| run.id)
            .collect();
        assert_eq!(at_path, [Some(id)], "one fight at the file, the open run");
        assert_eq!(
            held.standing(other),
            None,
            "the other fight is not listed there"
        );
    }

    #[test]
    fn the_replacement_picker_ranks_before_it_takes_five() {
        let (dir, active) = temp_campaign(campaign);
        for name in [
            "Ancient Fenstalker",
            "Bog Fenstalker",
            "Cave Fenstalker",
            "Dread Fenstalker",
            "Elder Fenstalker",
            "Fenstalker",
        ] {
            creature(dir.path(), name, false);
        }
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let names = |query: &str| -> Vec<String> {
            replacement_matches(&snapshot.creatures, query)
                .into_iter()
                .map(|c| c.name.clone())
                .collect()
        };
        assert_eq!(
            names("fenstalker"),
            [
                "Fenstalker",
                "Ancient Fenstalker",
                "Bog Fenstalker",
                "Cave Fenstalker",
                "Dread Fenstalker",
            ]
        );
        let listed: Vec<String> = snapshot
            .creatures
            .iter()
            .filter(|c| !c.linked)
            .take(5)
            .map(|c| c.name.clone())
            .collect();
        assert_eq!(names(""), listed);
        let ranked = || SEARCH_RANKED.with(std::cell::Cell::get);
        let first = snapshot.creatures[0].id;
        let mut page = Encounters {
            draft: Some(Draft::new()),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        page.set_search("fenstalker");
        let before = ranked();
        assert!(
            page.add_view(Roster::Encounter, Filter::default())
                .is_some()
        );
        let seen = ranked();
        assert!(seen > before, "the words ranked");
        let _ = page.add_view(Roster::Encounter, Filter::default());
        assert_eq!(ranked(), seen, "an unchanged frame ranks no creature");
        page.set_search("fen");
        let _ = page.add_view(Roster::Encounter, Filter::default());
        assert!(ranked() > seen, "new words rank again");
        let seen = ranked();
        page.draft.as_mut().unwrap().add(first, false);
        let _ = page.add_view(Roster::Encounter, Filter::default());
        assert!(ranked() > seen, "a change of the roster ranks again");
    }

    #[test]
    fn iter_2_b_npc_with_deleted_stat_block_stays_in_search_and_cannot_be_added() {
        let (dir, active) = temp_campaign(campaign);
        let text = splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: world\nsplat_name: Watchkeeper\nsplat_world:\n  type: npc\n  creature: {{id: {}, link: '[[Watchkeeper Guard]]'}}\n", Uuid::new_v4(), Uuid::new_v4()), "").unwrap();
        fs::create_dir_all(dir.path().join("NPCs")).unwrap();
        fs::write(dir.path().join("NPCs/Watchkeeper.md"), text).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        assert!(snapshot.creatures.iter().any(|c| c.name == "Watchkeeper"));
        assert!(
            !snapshot
                .run_creatures()
                .rows()
                .iter()
                .any(|creature| creature.entry.name == "Watchkeeper"),
            "the live run cannot add an NPC whose stat block is missing"
        );
        let watchkeeper = snapshot
            .search_list(false)
            .creatures()
            .find(|c| c.name == "Watchkeeper")
            .expect("the search lists the NPC");
        assert_eq!(
            watchkeeper.unavailable.as_deref(),
            Some("Watchkeeper Guard stat block not found")
        );
    }

    #[test]
    fn iter21_b_fd3_unread_roster_rows_end_with_one_file_line_at_the_last_words() {
        let long = "Encounters/The Emberfall Marches, Act Two/Shrine of Cinders beneath the Ashen Reaches.md";
        let flag = |line: usize, message: &str| {
            splat::content::layout::Flag::new(line, message.to_owned())
        };
        let row = |name: &str, line: usize| RosterFault {
            name: name.to_owned(),
            line,
            problem: String::new(),
            before: 0,
        };
        let saved = |line: usize, message: &str| -> splat::content::layout::Flag {
            serde_json::from_value(serde_json::json!({"line": line, "message": message})).unwrap()
        };
        assert_eq!(
            unread_notes(
                "Encounters/Shrine.md",
                &[saved(3, "Line 3: the date was not read.")],
                &[]
            ),
            [(
                "Encounters/Shrine.md: Line 3: the date was not read.".to_owned(),
                Tone::Warning
            )]
        );
        assert_eq!(
            unread_notes(
                "Encounters/Shrine.md",
                &[saved(20, "Line 20: the change was not read.")],
                &[row("Ember Cultist", 20)]
            ),
            [(
                "Ember Cultist: Line 20: the change was not read.".to_owned(),
                Tone::Error
            )]
        );
        for (flags, rows, path, expected, sentence) in [
            (
                vec![flag(3, "the date was not read.")],
                vec![],
                "Encounters/Shrine.md",
                vec!["Encounters/Shrine.md, line 3: The date was not read."],
                None,
            ),
            (
                vec![flag(20, "the change was not read.")],
                vec![row("Ember Cultist", 20)],
                "Encounters/Shrine.md",
                vec!["Ember Cultist · line 20: The change was not read."],
                Some(fix_roster_rows(1)),
            ),
            (
                vec![
                    flag(20, "the change “HP lots” was not read."),
                    flag(21, "the creature cell is empty."),
                    flag(4, "the date was not read."),
                ],
                vec![row("Ember Cultist", 20), row("Row on line 21", 21)],
                long,
                vec![
                    "Ember Cultist · line 20: The change “HP lots” was not read.",
                    "Row on line 21 · line 21: The creature cell is empty.",
                    "Line 4: The date was not read.",
                ],
                Some(fix_roster_rows(2)),
            ),
        ] {
            let notes = unread_notes(path, &flags, &rows);
            let (words, tones): (Vec<String>, Vec<Tone>) = notes.iter().cloned().unzip();
            assert_eq!(words, expected);
            for (flag, tone) in flags.iter().zip(&tones) {
                let roster_row = rows.iter().any(|row| row.line == flag.line);
                assert_eq!(
                    *tone,
                    if roster_row {
                        unread_rows_found(String::new()).tone().unwrap()
                    } else {
                        Tone::Warning
                    },
                    "line {}",
                    flag.line
                );
            }
            for row in &rows {
                let flag = flags.iter().find(|flag| flag.line == row.line).unwrap();
                let fault = RosterFault {
                    problem: flag.words().unwrap(),
                    ..row.clone()
                };
                assert!(words.contains(&fault.words()), "{}", fault.words());
                let reason = roster_fault_reason(path, std::slice::from_ref(&fault)).unwrap();
                assert!(
                    reason.contains(fault.words().trim_end_matches('.')),
                    "{reason}"
                );
            }
            let faults: Vec<RosterFault> = rows
                .iter()
                .map(|row| RosterFault {
                    problem: flags
                        .iter()
                        .find(|flag| flag.line == row.line)
                        .and_then(|flag| flag.words())
                        .unwrap(),
                    ..row.clone()
                })
                .collect();
            let reason = roster_fault_reason(path, &faults);
            assert_eq!(reason.is_some(), sentence.is_some(), "{reason:?}");
            if let (Some(reason), Some(sentence)) = (reason, sentence) {
                assert!(reason.ends_with(sentence), "{reason}");
            }
        }
    }

    #[test]
    fn roster_stats_use_the_search_order_and_keep_other_details_last() {
        assert_eq!(
            roster_detail("HP 11 · AC 12 · CR 1/4 · Temp 5 · XP 50 · as Guard"),
            format!(
                "CR 1/4 · XP 50 · HP 11 {} +5 · AC 12 · as Guard",
                icons::TEMP_HP
            )
        );
        assert_eq!(roster_detail("HP 11 · AC 12"), "HP 11 · AC 12");
    }
    #[test]
    fn missing_roster_names_never_fall_back_to_reference_keys() {
        let mut draft = Draft::new();
        let id = Uuid::new_v4();
        draft.add(id, false);
        let slot = &mut draft.setup.roster[0];
        slot.key = "actor_wolf_1".into();
        slot.party_slot = Some("party_slot_internal".into());
        for reference in [
            EntryRef::id(id),
            EntryRef {
                id: None,
                key: Some("package:wolf".into()),
                link: None,
            },
        ] {
            slot.creature = Some(reference);
            let mut known = BTreeMap::new();
            let label = roster_name(slot, None, &known);
            assert_eq!(label, "Missing creature");
            known.insert(
                slot.creature.as_ref().unwrap().label(),
                "Cinder Wolf 1".into(),
            );
            assert_eq!(roster_name(slot, None, &known), "Cinder Wolf 1");
        }
        slot.overrides = yaml("{name: Last known wolf}")
            .as_mapping()
            .unwrap()
            .clone();
        assert_eq!(roster_name(slot, None, &BTreeMap::new()), "Last known wolf");
    }

    #[test]
    fn edited_roster_rechecks_a_failed_start_and_undo_restores_its_reason() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Cinder Wolf", false);
        let goblin = creature(dir.path(), "Goblin", false);
        let guard = creature(dir.path(), "Guard", false);
        let old = Snapshot::load(&active, &[]).unwrap();
        fs::remove_file(dir.path().join("Cinder Wolf.md")).unwrap();
        fs::remove_file(dir.path().join("Goblin.md")).unwrap();
        let mut snapshot = Snapshot::load(&active, &[]).unwrap();
        snapshot.keep_known_names(&old);
        let mut mixed = Draft::new();
        mixed.add(id, false);
        mixed.add(guard, false);
        mixed.add(goblin, false);
        mixed.add(id, false);
        assert_eq!(
            mixed.validate(&snapshot).unwrap_err().text,
            "Choose replacements for the 2 Cinder Wolf rows and the Goblin row before you save or start a fight."
        );
        mixed.setup.roster[3].overrides = yaml("{name: Ash}").as_mapping().unwrap().clone();
        assert_eq!(
            mixed.validate(&snapshot).unwrap_err().text,
            "Choose replacements for the Cinder Wolf row, the Goblin row and the Ash row before you save or start a fight."
        );
        let mut draft = Draft::new();
        draft.add(id, false);
        draft.add(id, false);
        let error = draft.validate(&snapshot).unwrap_err();
        assert_eq!(
            error.text,
            "Choose replacements for the 2 Cinder Wolf rows before you save or start a fight."
        );
        let mut encounters = Encounters {
            snapshot: Some(snapshot),
            validation_path: Some(draft.path.clone()),
            draft: Some(draft),
            error: Some(EditorMessage::Refused(error)),
            refusal_watch: true,
            ..Default::default()
        };
        encounters.draft.as_mut().unwrap().setup.roster.pop();
        encounters.refresh_validation_error(true);
        assert!(encounters.error_text().unwrap().starts_with(
            "Choose a replacement for the Cinder Wolf row before you save or start a fight."
        ));
        let missing = encounters.draft.as_ref().unwrap().setup.roster.clone();
        encounters.draft.as_mut().unwrap().setup.roster.clear();
        encounters.refresh_validation_error(true);
        assert!(encounters.error.is_none());
        encounters.draft.as_mut().unwrap().setup.roster = missing;
        encounters.refresh_validation_error(true);
        assert!(encounters.error_text().unwrap().starts_with(
            "Choose a replacement for the Cinder Wolf row before you save or start a fight."
        ));

        encounters.active = Some(active.clone());
        let shows = |encounters: &Encounters, words: &str| {
            encounters
                .error_text()
                .is_some_and(|error| error.starts_with(words))
        };
        let one = "Choose a replacement for the Cinder Wolf row before you save or start a fight.";
        let two =
            "Choose replacements for the 2 Cinder Wolf rows before you save or start a fight.";
        let _ = encounters.editor_frame(&active);
        assert!(shows(&encounters, one), "refusal-check-shown");
        let row = encounters.draft.as_ref().unwrap().setup.roster[0].clone();
        encounters.draft.as_mut().unwrap().setup.roster.push(row);
        let _ = encounters.editor_frame(&active);
        assert!(shows(&encounters, two), "refusal-check-edit");
        encounters.discard_draft(&active);
        assert!(
            encounters.draft.is_none() && encounters.error.is_none(),
            "refusal-check-discard"
        );
        encounters.undo_discard();
        let _ = encounters.editor_frame(&active);
        assert!(shows(&encounters, two), "refusal-check-undo");
        encounters.draft.as_mut().unwrap().setup.roster.clear();
        let _ = encounters.editor_frame(&active);
        assert!(encounters.error.is_none(), "refusal-cleared-on-pass");
    }

    #[test]
    fn a_refresh_keeps_the_name_of_a_deleted_creature() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Cinder Wolf", false);
        let old = Snapshot::load(&active, &[]).unwrap();
        fs::remove_file(dir.path().join("Cinder Wolf.md")).unwrap();
        let mut refreshed = Snapshot::load(&active, &[]).unwrap();
        refreshed.keep_known_names(&old);
        let mut draft = Draft::new();
        draft.add(id, false);
        assert_eq!(
            roster_name(
                &draft.setup.roster[0],
                None,
                &refreshed.known_creature_names
            ),
            "Cinder Wolf"
        );
    }

    #[test]
    fn bulk_replacement_keeps_names_and_starting_values() {
        let (dir, active) = temp_campaign(campaign);
        let wolf = creature(dir.path(), "Cinder Wolf", false);
        let guard = creature(dir.path(), "Guard", false);
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let mut draft = Draft::new();
        draft.add(wolf, false);
        draft.add(wolf, false);
        draft.setup.roster[0].initial.insert("hp".into(), 7.into());
        let before = draft.setup.roster.clone();
        replace_roster(&mut draft.setup.roster, 0, guard, true, &snapshot);
        assert!(
            draft
                .setup
                .roster
                .iter()
                .all(|slot| slot.creature == Some(EntryRef::id(guard)))
        );
        assert!(
            draft
                .setup
                .roster
                .iter()
                .all(|slot| slot.overrides["name"] == Value::String("Cinder Wolf".into()))
        );
        assert_eq!(draft.setup.roster[0].initial, before[0].initial);
        assert_eq!(draft.setup.roster[0].side, before[0].side);

        let cultist = creature(dir.path(), "Ember Cultist", false);
        let mut draft = Draft::new();
        draft.add(cultist, false);
        draft.add(cultist, false);
        let before = draft.setup.roster.clone();
        fs::remove_file(dir.path().join("Ember Cultist.md")).unwrap();
        for all in [false, true] {
            draft.setup.roster.clone_from(&before);
            draft.replace_missing(0, wolf, all, &snapshot);
            let undo = draft.take_new_results().pop().unwrap();
            let mut expected = before.clone();
            expected.push(draft.add(guard, false).clone());
            assert!(
                undo.holds(&draft),
                "unrelated Add keeps replacement Undo, all={all}"
            );
            draft.undo_result(&undo);
            assert_eq!(
                draft.setup.roster, expected,
                "only repaired rows come back, all={all}"
            );
        }
    }

    #[test]
    fn undo_discard_stays_in_its_campaign() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (first, second) = (campaign(a.path()), campaign(b.path()));
        let mut encounters = Encounters {
            discarded: Some(Draft::new()),
            active: Some(first.clone()),
            ..Default::default()
        };
        encounters.reload(first);
        assert!(encounters.discarded.is_some(), "a refresh keeps the undo");
        encounters.reload(second);
        assert!(encounters.discarded.is_none(), "another campaign drops it");
    }

    #[test]
    fn a_dirty_draft_of_the_other_kind_does_not_end_an_undo() {
        let mut encounters = Encounters {
            discarded: Some(Draft::new()),
            group_draft: Some(GroupDraft::new()),
            ..Default::default()
        };
        assert!(encounters.draft_dirty());
        encounters.expire_discards();
        assert!(encounters.discarded.is_some());
    }

    #[test]
    fn a_refresh_keeps_settings_only_while_they_are_being_edited() {
        let (_dir, active) = temp_campaign(campaign);
        let file = || Snapshot::load(&active, &[]).unwrap().saved_options;
        let baseline = || CampaignDocument::load(&active).unwrap().text;
        let mut encounters = Encounters {
            active: Some(active.clone()),
            snapshot: Some(Snapshot::load(&active, &[]).unwrap()),
            ..Default::default()
        };
        let saved_rules = file().rules;
        crate::encounter_settings::save_folder(
            CombatFolder::Runs,
            "Elsewhere",
            &active,
            &baseline(),
        )
        .unwrap();
        encounters.refresh_now(&active, &[]);
        assert_eq!(
            encounters
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.saved_options.folder.as_str()),
            Some("Elsewhere"),
            "the file decides"
        );
        assert_eq!(encounters.folder(CombatFolder::Runs), Some("Elsewhere"));

        encounters.set_folder(CombatFolder::Runs, "Runs  ");
        encounters.set_roster_ties(!saved_rules.initiative.roster_ties);
        encounters.save_folder(CombatFolder::Runs, &active);
        assert_eq!(
            encounters.settings.folder(CombatFolder::Runs).message(),
            None
        );
        let reread = file();
        assert_eq!(
            match &encounters.settings.folder(CombatFolder::Runs).result {
                settings_drafts::FolderResult::Saved(value, _) => Some(value),
                _ => None,
            },
            Some(&reread.folder),
            "#519: the record is what the file holds, so the reload keeps Saved"
        );
        assert_eq!(
            reread.rules, saved_rules,
            "the folder's commit writes the rules as the file held them"
        );
        assert!(
            !active.path.join("Rules/Encounter Initiative.md").exists(),
            "the folder's commit writes no rule note"
        );
        assert!(
            encounters.snapshot.is_none() && encounters.settings_unsaved(),
            "while the read after the save runs, the rules draft is still unsaved"
        );
        let made = crate::encounter_settings::make_house_rule_note(&active).unwrap();
        encounters.refresh_now(&active, &[]);
        assert_eq!(encounters.folder(CombatFolder::Runs), Some("Runs"));
        assert_eq!(
            encounters.run_form().map(|form| form.roster_ties),
            Some(!saved_rules.initiative.roster_ties),
            "the read kept the rules draft"
        );
        encounters.set_folder(CombatFolder::Runs, "Typed later");
        encounters.save_run_settings(&active);
        assert_eq!(encounters.settings.rules_error, None);
        let reread = file();
        assert_eq!(
            reread.folder.as_str(),
            "Runs",
            "the rules' commit writes the saved folder as it is"
        );
        assert_eq!(
            reread.rules.initiative.roster_ties,
            !saved_rules.initiative.roster_ties
        );
        assert_eq!(
            reread.rules.in_play,
            vec![made.entry.id],
            "the house rule put in play outside Splat stays in the file"
        );
        assert!(
            encounters.folder_unsaved(CombatFolder::Runs),
            "the rules' commit kept the folder draft"
        );
        encounters.refresh_now(&active, &[]);
        assert_eq!(encounters.folder(CombatFolder::Runs), Some("Typed later"));

        let mode = crate::encounter_settings::Grouping::BySide;
        encounters.set_grouping(mode);
        assert_eq!(encounters.run_form().unwrap().grouping, mode);
        fs::write(
            active.path.join("Rules/Encounter Initiative.md"),
            format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: rule\nsplat_name: Other\n---\n",
                Uuid::new_v4()
            ),
        )
        .unwrap();
        encounters.save_run_settings(&active);
        let failed = encounters.settings.rules_error.clone();
        assert!(failed.is_some(), "the rules' Save failed");
        encounters.save_folder(CombatFolder::Runs, &active);
        assert!(
            !encounters.folder_unsaved(CombatFolder::Runs),
            "the folder saved"
        );
        assert_eq!(
            encounters.settings.rules_error, failed,
            "the folder's commit leaves the rules' answer"
        );

        encounters.refresh_now(&active, &[]);
        encounters.set_folder(CombatFolder::Runs, "Mine");
        crate::encounter_settings::save_folder(CombatFolder::Runs, "Theirs", &active, &baseline())
            .unwrap();
        encounters.refresh_now(&active, &[]);
        assert_eq!(encounters.folder(CombatFolder::Runs), Some("Mine"));
        assert!(
            !encounters
                .folder_row(CombatFolder::Runs, &active)
                .is_some_and(|row| row.state.can_save()),
            "Save waits on the conflict"
        );
        encounters
            .settings
            .folder_mut(CombatFolder::Runs)
            .draft
            .keep_mine(&"Theirs".into());
        assert!(
            encounters
                .folder_row(CombatFolder::Runs, &active)
                .is_some_and(|row| row.state.can_save()),
            "the DM kept their folder"
        );
        let kind = CombatFolder::Groups;
        encounters.set_folder(kind, "Mine");
        encounters.discard_folder(kind);
        assert!(encounters.settings.folder(kind).discarded());
        crate::encounter_settings::save_folder(kind, "New groups", &active, &baseline()).unwrap();
        encounters.refresh_now(&active, &[]);
        assert!(
            !encounters.settings.folder(kind).discarded(),
            "a change to this folder ends its Undo"
        );
        let manifest = active.path.join("Campaign.md");
        let broken = baseline().replace("splat_group_folder: New groups", "splat_group_folder: 12");
        fs::write(&manifest, &broken).unwrap();
        encounters.refresh_now(&active, &[]);
        assert_eq!(encounters.folder(kind), Some(""));
        let invalid = encounters.folder_row(kind, &active).unwrap().state.word();
        encounters.set_folder(kind, "../outside");
        encounters.save_folder(kind, &active);
        let refused = encounters.folder_row(kind, &active).unwrap().state.word();
        assert_eq!((invalid.words(), refused.words()), ("Invalid", "Not saved"));
        encounters.set_folder(kind, "Repaired");
        fs::write(
            &manifest,
            broken.replace("splat_group_folder: 12", "splat_group_folder: 13"),
        )
        .unwrap();
        encounters.refresh_now(&active, &[]);
        assert!(
            !encounters
                .folder_row(kind, &active)
                .unwrap()
                .state
                .can_save(),
            "a sync changed the mistyped value"
        );
    }

    #[test]
    fn undo_discard_waits_while_the_other_kind_of_draft_is_open() {
        let (_dir, active) = temp_campaign(campaign);
        let ctx = StateContext::new();
        let mut encounters = Encounters {
            discarded: Some(Draft::new()),
            group_draft: Some(GroupDraft::new()),
            ..Default::default()
        };
        assert!(!encounters.editor_head_act(&ctx, &active, &[], model::HeadAct::Discard));
        assert!(!encounters.encounter_undo_ready());
        encounters.group_draft = None;
        assert!(encounters.encounter_undo_ready(), "back at the list");

        let mut encounters = Encounters {
            discarded_group: Some(GroupDraft::new()),
            draft: Some(Draft::new()),
            ..Default::default()
        };
        assert!(!encounters.group_head_act(&ctx, &active, &[], model::HeadAct::Discard));
        assert!(!encounters.group_undo_ready());
        encounters.draft = None;
        assert!(encounters.group_undo_ready(), "back at the list");
    }
    use splat_content_ui::test_support::{temp_campaign, with_document};

    fn campaign(root: &std::path::Path) -> Campaign {
        let campaign = Campaign {
            id: Uuid::new_v4(),
            name: "Test campaign".into(),
            path: root.into(),
            dndbeyond_campaign_id: Some("123".into()),
            dndbeyond_campaign_name: None,
        };
        with_document(campaign)
    }
    fn creature(root: &std::path::Path, name: &str, party: bool) -> Uuid {
        let text = crate::library::note_text(name, "creature", None)
            .replace("| Hit Points |  |", "| Hit Points | 1 |")
            .replace("| Armor Class |  |", "| Armor Class | 10 |");
        let text = if party {
            patch_fields(
                &text,
                &[(
                    "splat_external",
                    Some(yaml("{provider: dndbeyond, campaign_id: '123'}")),
                )],
            )
            .unwrap()
        } else {
            text
        };
        splat_content_ui::test_support::write_note_fixture(root, &format!("{name}.md"), None, &text)
            .unwrap()
            .id
    }
    #[test]
    fn start_fight_with_saves_one_encounter_and_starts_it_again() {
        use crate::world::StartFight;
        let (dir, active) = temp_campaign(campaign);
        let party = creature(dir.path(), "Kestrel Dunmoor", true);
        let bandit = creature(dir.path(), "Bandit", false);
        let fixture = |name: &str, creature: &str| {
            splat::content::formats::fixture(
                "Fixture.md",
                &format!(
                    "splat_id: {}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n  type: npc\n{creature}",
                    Uuid::new_v4()
                ),
                "",
            )
            .unwrap()
        };
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Varra.md",
            None,
            &fixture("Captain Varra", ""),
        )
        .unwrap();
        let fresh = || Encounters {
            snapshot: Some(Snapshot::load(&active, &[]).unwrap()),
            active: Some(active.clone()),
            ..Default::default()
        };
        let encounter = |name: &str| dir.path().join(format!("Encounters/{name}.md"));
        let with_bandit = StartFight {
            name: "Bandit".into(),
            creature: Some(bandit),
            npc: false,
        };
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        let run = encounters.run.take().expect("the run starts");
        let source = run.source();
        let saved = Draft::open(dir.path(), "Encounters/Fight with Bandit.md").unwrap();
        let mut ids: Vec<_> = saved
            .setup
            .roster
            .iter()
            .filter_map(|slot| slot.creature.as_ref()?.id)
            .collect();
        ids.sort();
        let mut wanted = vec![party, bandit];
        wanted.sort();
        assert_eq!(ids, wanted, "the party and the creature");
        assert_eq!(source, saved.id);
        fs::remove_file(run.path().unwrap()).unwrap();
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert_eq!(
            encounters.run.as_ref().map(|run| run.source()),
            Some(saved.id)
        );
        assert!(
            !encounter("Fight with Bandit 2").exists(),
            "no second encounter"
        );
        encounters.run = None;
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert!(encounters.run.is_some());
        assert!(encounter("Fight with Bandit 2").exists());
        let mut three = Draft::new();
        three.add(party, true);
        three.add(bandit, false);
        three.setup.roster[1].count = RowCount::new(3);
        three.name = "Fight with Bandit 3".into();
        three.save(&active, &[]).unwrap();
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert_ne!(
            encounters.run.as_ref().map(|run| run.source()),
            Some(three.id),
            "Start fight does not reuse the fight with three bandits"
        );
        assert!(encounter("Fight with Bandit 4").exists());

        let mut encounters = fresh();
        encounters.start_fight_with(
            &StartFight {
                name: "Captain Varra".into(),
                creature: None,
                npc: true,
            },
            &active,
            &[],
        );
        let run = encounters.run.as_ref().expect("the run starts");
        assert_eq!(run.made_up_name(), Some("Captain Varra"));
        let saved = Draft::open(dir.path(), "Encounters/Fight with Captain Varra.md").unwrap();
        assert_eq!(saved.setup.roster.len(), 1);

        for (name, change) in [("Scout", 0), ("Lookout", 1)] {
            let mut other = Draft::new();
            other.name = format!("Fight with {name}");
            other.add(party, true);
            other.add(bandit, false);
            if change == 0 {
                other.setup.roster[1].initial.insert("hp".into(), 3.into());
            } else {
                other.setup.repeatable = true;
            }
            other.save(&active, &[]).unwrap();
            let mut encounters = fresh();
            encounters.start_fight_with(
                &StartFight {
                    name: name.into(),
                    creature: Some(bandit),
                    npc: false,
                },
                &active,
                &[],
            );
            assert!(encounters.run.is_some());
            assert!(
                encounter(&format!("Fight with {name} 2")).exists(),
                "{name}: a new encounter, not the one with other values"
            );
        }

        let mut encounters = fresh();
        let late = creature(dir.path(), "Late Arrival", true);
        encounters.start_fight_with(
            &StartFight {
                name: "Ruffian".into(),
                creature: Some(bandit),
                npc: false,
            },
            &active,
            &[],
        );
        assert!(encounters.run.is_some(), "the run starts");
        let saved = Draft::open(dir.path(), "Encounters/Fight with Ruffian.md").unwrap();
        assert!(
            saved
                .setup
                .roster
                .iter()
                .any(|slot| slot.creature.as_ref().and_then(|r| r.id) == Some(late)),
            "Start fight must include the party on disk at the click"
        );

        let mut encounters = fresh();
        encounters.draft = Some(Draft::new());
        let before = fs::read_dir(dir.path().join("Encounters")).unwrap().count();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert!(encounters.run.is_none());
        assert_eq!(encounters.error_text(), Some(BLOCKED_BY_DRAFT));
        assert_eq!(
            fs::read_dir(dir.path().join("Encounters")).unwrap().count(),
            before
        );

        let kept = encounters.draft.as_ref().map(|draft| draft.id);
        encounters.error = None;
        encounters.new_from_plan(None);
        assert_eq!(
            encounters.draft.as_ref().map(|d| d.id),
            kept,
            "New fight keeps it"
        );
        assert_eq!(encounters.error_text(), Some(BLOCKED_BY_DRAFT));
        encounters.error = None;
        assert_eq!(
            encounters.new_group_in_plan(),
            PlanOpen::Refused(BLOCKED_BY_DRAFT)
        );
        assert!(encounters.group_draft.is_none(), "New group is refused");
        assert_eq!(encounters.error_text(), Some(BLOCKED_BY_DRAFT));
        encounters.error = None;
        assert_eq!(
            encounters.open_group_in_plan("Groups/Any.md", &active),
            PlanOpen::Refused(BLOCKED_BY_DRAFT)
        );
        assert!(
            encounters.group_draft.is_none(),
            "a group is not opened over it"
        );
        assert_eq!(encounters.draft.as_ref().map(|d| d.id), kept);
        assert_eq!(encounters.error_text(), Some(BLOCKED_BY_DRAFT));
        let mut encounters = fresh();
        encounters.group_draft = Some(GroupDraft::new());
        let group = encounters.group_draft.as_ref().map(GroupDraft::id);
        let group_reason = PlanOpen::Refused(design::Unsaved::Group.reason());
        assert_eq!(
            encounters.open_group_in_plan("Groups/Any.md", &active),
            group_reason
        );
        assert_eq!(encounters.new_group_in_plan(), group_reason);
        assert_eq!(encounters.new_from_plan(None), group_reason);
        assert_eq!(encounters.group_draft.as_ref().map(GroupDraft::id), group);
        assert!(
            encounters.draft.is_none(),
            "no new fight over the changed group"
        );
        assert_eq!(
            encounters.error_text(),
            Some(design::Unsaved::Group.reason())
        );
        let mut encounters = fresh();
        encounters.new_from_plan(None);
        assert!(
            encounters.draft.is_some(),
            "a new fight opens with nothing unsaved"
        );
        assert_eq!(encounters.error, None);
    }

    #[test]
    fn a_named_npc_uses_its_stat_block_and_existing_name_override() {
        let (dir, campaign) = temp_campaign(campaign);
        let stat = creature(dir.path(), "Guard", false);
        let ana = creature(dir.path(), "Ana", true);
        let text = splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: world\nsplat_name: Rook Ambry\nsplat_world:\n  type: npc\n  creature: {{id: {stat}}}\n", Uuid::new_v4()), "").expect("schema-2 fixture");
        let npc =
            splat_content_ui::test_support::write_note_fixture(dir.path(), "Rook.md", None, &text)
                .unwrap()
                .id;
        let other = stat_creature(dir.path(), "Other Guard", 23);
        let folder = dir.path().join("City");
        fs::create_dir_all(&folder).unwrap();
        fs::rename(dir.path().join("Other Guard.md"), folder.join("Guard.md")).unwrap();
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(npc).unwrap()];
        let mut reader = crate::world::Reader::default();
        reader.press_change("creature", item);
        reader.pick_and_change(
            crate::world::model::PickAct::Match(index.position(other).unwrap()),
            item,
            &index,
            &campaign,
        );
        let file = dir.path().join("Rook.md");
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("[[City/Guard|Other Guard]]")
        );
        let picked = Snapshot::load(&campaign, &[]).unwrap();
        let row = picked
            .search_list(false)
            .creatures()
            .find(|c| c.id == npc)
            .expect("a path-linked NPC is offered");
        assert!(row.detail.starts_with("NPC · as Other Guard"));
        assert_eq!(picked.stat_id(npc), other);
        let mut draft = Draft::new();
        draft.add_participant(npc, &row.name, false, row.npc_stat, AddAs::More(None));
        let slot = &draft.setup.roster[0];
        assert_eq!(slot.creature.as_ref().unwrap().id, Some(other));
        assert_eq!(
            picked.npc_name_for(&picked.catalogue.entries[&other].entry, &slot.overrides),
            Some("Rook Ambry")
        );
        let arrivals = picked.run_creatures();
        let form = crate::encounter_run::ad_hoc::AdHoc {
            query: "Rook Ambry".into(),
            ..Default::default()
        };
        let group = form.group(form.check(arrivals.rows()).expect("the NPC has HP"));
        let member = &group.members[0];
        assert_eq!(member.entry.id, other);
        assert_eq!(member.entry.stat("max_hp"), Some(23));
        assert_eq!(member.overrides.name.as_deref(), Some("Rook Ambry"));
        assert_eq!(
            member.entry.fields["splat_run_npc_name"].as_str(),
            Some("Rook Ambry")
        );

        let key = slot.key.clone();
        let mut page = Encounters {
            draft: Some(draft),
            snapshot: Some(picked),
            group_draft: Some(GroupDraft::new()),
            ..Default::default()
        };
        page.set_search("Rook");
        let in_roster = |page: &mut Encounters| {
            page.add_view(Roster::Encounter, Filter::default())
                .unwrap()
                .results
                .iter()
                .find(|row| row.id == npc)
                .unwrap()
                .in_roster
        };
        assert!(in_roster(&mut page));
        use groups::view::{ChangeEdit, ChangesOf};
        page.edit_changes(
            &ChangesOf::Row(key),
            ChangeEdit::Name("Someone else".into()),
        );
        assert!(
            !in_roster(&mut page),
            "a rename frees the NPC in the same search"
        );
        page.add_result(Roster::Group, npc);
        assert_eq!(page.group_members().unwrap(), [(other.to_string(), 1)]);
        page.edit_group(|group| group.name("City watch"));
        page.save_group_draft(&StateContext::new(), &campaign, &[]);
        let reopened = Snapshot::load(&campaign, &[]).unwrap();
        let saved = &reopened.groups[0].members[0];
        assert_eq!(saved.entry.id, other);
        assert_eq!(saved.overrides.name.as_deref(), Some("Rook Ambry"));
        assert_eq!(
            saved.entry.fields["splat_run_npc_name"].as_str(),
            Some("Rook Ambry")
        );

        let path_link = fs::read_to_string(&file).unwrap();
        let short = path_link.replace("[[City/Guard|Other Guard]]", "[[Guard]]");
        fs::write(&file, &short).unwrap();
        let missing = || {
            let read = Snapshot::load(&campaign, &[]).unwrap();
            assert!(read.creature_by_id(npc).unwrap().unavailable.is_some());
            assert!(
                read.creature_by_id(npc)
                    .and_then(|row| row.npc_stat)
                    .is_none()
            );
        };
        missing();
        fs::rename(folder.join("Guard.md"), folder.join("Other.md")).unwrap();
        assert_eq!(Snapshot::load(&campaign, &[]).unwrap().stat_id(npc), stat);
        fs::write(folder.join("Guard.md"), "# A plain note\n").unwrap();
        missing();
        fs::write(&file, short.replace("[[Guard]]", "[[Other Guard]]")).unwrap();
        missing();
        fs::write(&file, &text).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert!(
            snapshot
                .creatures
                .iter()
                .any(|c| c.id == npc && c.detail.starts_with("NPC · as Guard · CR "))
        );
        let mut draft = Draft::new();
        let result = snapshot
            .creatures
            .iter()
            .find(|creature| creature.id == npc)
            .unwrap();
        draft.add_participant(npc, &result.name, false, result.npc_stat, AddAs::More(None));
        assert!(result.on_roster(&draft, &snapshot.catalogue));
        assert!(!result.on_roster(&Draft::new(), &snapshot.catalogue));
        assert_eq!(
            draft.setup.roster[0].creature.as_ref().unwrap().id,
            Some(stat)
        );
        assert_eq!(
            draft.setup.roster[0].overrides["name"].as_str(),
            Some("Rook Ambry")
        );
        draft.save(&campaign, &[]).unwrap();
        let reopened = Draft::open(dir.path(), &draft.path).unwrap();
        assert_eq!(
            reopened.setup.roster[0].overrides,
            draft.setup.roster[0].overrides
        );
        use splat_content_ui::lookup::{EntryFile, Folder};
        let file = |id: Uuid, path: &str| EntryFile {
            folder: Folder::Campaign,
            path: path.to_owned(),
            id,
            heading: None,
        };
        let (guard, rook, ana) = (
            file(stat, "Guard.md"),
            file(npc, "Rook.md"),
            file(ana, "Ana.md"),
        );
        let mut page = Encounters {
            draft: Some(draft),
            group_draft: Some(GroupDraft::new()),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        assert!(page.drop_adds(Roster::Encounter, &guard).is_some());
        assert_eq!(
            page.drop_adds(Roster::Encounter, &rook),
            None,
            "the NPC in the roster does not land again"
        );
        for (other, why) in [
            (
                EntryFile {
                    folder: Folder::Package(Uuid::new_v4()),
                    ..guard.clone()
                },
                "another folder's file of the id",
            ),
            (
                EntryFile {
                    path: "Guard copy.md".to_owned(),
                    ..guard.clone()
                },
                "another file of the id",
            ),
            (
                EntryFile {
                    heading: Some("Actions".to_owned()),
                    ..guard.clone()
                },
                "a heading",
            ),
        ] {
            assert_eq!(page.drop_adds(Roster::Encounter, &other), None, "{why}");
        }
        let roster = |page: &Encounters| page.draft.as_ref().unwrap().setup.roster.clone();
        let before = roster(&page);
        assert!(page.add_dropped(Roster::Group, &guard));
        assert_eq!(
            page.group_members().map(|members| members.len()),
            Some(1),
            "the group on screen gains the Guard"
        );
        assert_eq!(
            roster(&page),
            before,
            "the encounter left open stays as it was"
        );
        assert!(page.add_dropped(Roster::Encounter, &guard));
        assert!(page.add_dropped(Roster::Encounter, &guard));
        let guards = roster(&page);
        assert_eq!(guards.iter().map(Slot::count).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(guards[0], before[0]);
        assert!(page.drop_adds(Roster::Encounter, &ana).is_some());
        page.set_search("Ana");
        let offered = |page: &mut Encounters, roster: Roster, id: Uuid| {
            page.add_view(roster, Filter::default())
                .is_some_and(|add| add.results.iter().any(|row| row.id == id && !row.in_roster))
        };
        assert!(!offered(&mut page, Roster::Group, ana.id));
        assert_eq!(
            page.drop_adds(Roster::Group, &ana),
            None,
            "a party member does not land on a group"
        );
        page.new_owned_group();
        page.set_search("Rook");
        assert!(offered(&mut page, Roster::Encounter, npc));
        assert!(
            page.drop_adds(Roster::Encounter, &rook).is_some(),
            "the NPC on the roster lands on the encounter's own group, as its Add offers it"
        );
    }

    #[test]
    fn iter2_d_duplicate_npc_keeps_its_name_classification() {
        let (dir, active) = temp_campaign(campaign);
        let stat = creature(dir.path(), "Guard", false);
        let text = splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: world\nsplat_name: Rook Ambry\nsplat_world:\n  type: npc\n  creature: {{id: {stat}}}\n", Uuid::new_v4()), "").unwrap();
        splat_content_ui::test_support::write_note_fixture(dir.path(), "Rook.md", None, &text)
            .unwrap();
        let overrides = yaml("{name: Rook Ambry}").as_mapping().unwrap().clone();
        for copies in 0..=2 {
            if copies > 0 {
                let folder = dir.path().join(format!("Folder {copies}"));
                fs::create_dir(&folder).unwrap();
                fs::write(folder.join("Copy.md"), &text).unwrap();
            }
            let snapshot = Snapshot::load(&active, &[]).unwrap();
            let guard = &snapshot.catalogue.entries[&stat].entry;
            assert_eq!(
                snapshot.npc_name_for(guard, &overrides),
                Some("Rook Ambry"),
                "copy count: {copies}"
            );
            let other_name = yaml("{name: Someone else}").as_mapping().unwrap().clone();
            assert_eq!(snapshot.npc_name_for(guard, &other_name), None);
            let other_stat = snapshot
                .catalogue
                .entries
                .values()
                .find(|item| item.entry.kind == "creature" && item.entry.id != stat)
                .unwrap();
            assert_eq!(snapshot.npc_name_for(&other_stat.entry, &overrides), None);
            if copies > 0 {
                assert!(snapshot.catalogue.duplicate_world().next().is_some());
            }
        }
        let ctx = StateContext::new();
        let notes = crate::world::texts::WorldNotes::default();
        let mut page = Encounters::with_world_notes(&notes);
        page.active = Some(active.clone());
        let earlier = "Folder 1/Copy.md";
        let later = "Folder 2/Copy.md";
        let index = crate::lookup::ContentIndex::load(&[], Some(&active)).unwrap();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(index));
        let repairs = page.duplicate_repairs(&ctx);
        for path in [earlier, later] {
            let (copy, _, _) = repairs[0]
                .files
                .iter()
                .find(|(copy, _, _)| copy.path() == path)
                .unwrap();
            page.separate_copy(&ctx, &active, copy);
        }
        assert_eq!(
            notes.texts().writes(),
            2,
            "both separations write through the window's World store"
        );
        let saved = fs::read(active.path.join(later)).unwrap();
        let frame = design::outcome::PaneFrame::new();
        let lines: Vec<_> = page
            .separation_lines(&frame, &active.path)
            .into_iter()
            .map(|line| line.into_plain())
            .collect();
        assert_eq!(
            lines
                .iter()
                .map(|line| (
                    line.words.as_str(),
                    line.undo.as_ref().unwrap().label.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                (
                    "Folder 2/Copy.md is now a separate note.",
                    "Undo separate Folder 2/Copy.md"
                ),
                (
                    "Folder 1/Copy.md is now a separate note.",
                    "Undo separate Folder 1/Copy.md"
                ),
            ]
        );
        let ticket = |i: usize| lines[i].press_undo().unwrap().ticket.unwrap();
        let mut other = active.clone();
        other.path = dir.path().join("Other");
        page.active = Some(other.clone());
        page.undo_separation(&ctx, ticket(1), &other);
        assert!(
            page.separation_error.is_none() && page.separations.get_by(&ticket(1)).is_some(),
            "A stale press never tries to restore in another root"
        );
        page.active = Some(active.clone());
        page.undo_separation(&ctx, ticket(1), &active);
        assert_eq!(
            notes.texts().writes(),
            3,
            "Undo writes through the window's World store once"
        );
        assert!(
            fs::read_to_string(active.path.join(earlier)).unwrap() == text
                && page.separations.get_by(&ticket(1)).is_none()
                && page.separations.get_by(&ticket(0)).is_some()
                && fs::read(active.path.join(later)).unwrap() == saved,
            "Undo restores only the earlier copy and keeps the later ticket"
        );
    }

    #[test]
    fn empty_search_puts_campaign_creatures_before_equal_book_names() {
        let (dir, active) = temp_campaign(campaign);
        let own = creature(dir.path(), "Aboleth", false);
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let matches: Vec<_> = snapshot
            .creatures
            .iter()
            .filter(|creature| creature.name == "Aboleth")
            .collect();
        assert_eq!(matches[0].id, own);
        assert_eq!(matches[1].origin, crate::lookup::Origin::Book);
    }

    #[test]
    fn save_reopen_party_and_duplicate_monsters_preserves_order_identity_and_state() {
        let (dir, campaign) = temp_campaign(campaign);
        let pc = creature(dir.path(), "Hero", true);
        let monster = creature(dir.path(), "Monster", false);
        let mut d = Draft::new();
        d.name = "Ambush".into();
        d.add(pc, true);
        d.add(monster, false);
        d.add(monster, false);
        d.setup.roster[1].initial.insert("hp".into(), 7.into());
        d.setup.roster[2].initial.insert("hp".into(), 12.into());
        d.setup.roster[2]
            .initial
            .insert("temporary_hp".into(), 3.into());
        let before_first_save = serde_json::to_value(&d).unwrap();
        d.save(&campaign, &[]).unwrap();
        assert!(!d.dirty());
        let reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(reopened.name, "Ambush");
        assert_eq!(reopened.setup, d.setup);
        assert_ne!(reopened.setup.roster[1].key, reopened.setup.roster[2].key);
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let mut page = Encounters {
            draft: Some(reopened),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        let key = page.draft.as_ref().unwrap().setup.roster[0].key.clone();
        page.edit_draft(|draft| {
            draft.side(&key, "enemies");
            draft.count(&key, 3);
        });
        assert_eq!(
            page.draft.as_ref().unwrap().setup.roster[0].count(),
            1,
            "moving a character to another side cannot make it repeatable"
        );
        page.draft.as_mut().unwrap().setup.roster[0].count = RowCount::new(2);
        let view = page
            .roster_view(
                &StateContext::new(),
                &splat_party::party::Party::default(),
                false,
            )
            .unwrap();
        assert_eq!(view.rows[0].max_count(), 2);
        assert_eq!(
            view.rows[1].max_count(),
            content::encounter_group::MAX_COUNT
        );
        page.edit_draft(|draft| draft.count(&key, 1));
        assert_eq!(page.draft.as_ref().unwrap().setup.roster[0].count(), 1);
        let row = page.roster_slots()[1].0.clone();
        page.edit_draft(|draft| draft.count(&row, 3));
        let before = page.draft.as_ref().unwrap().setup.roster.clone();
        page.roster_act(&row, model::RosterAct::Duplicate);
        let draft = page.draft.as_mut().unwrap();
        assert_eq!(
            draft.setup.roster[2].count(),
            3,
            "Duplicate copies the whole count"
        );
        let undo = draft.take_new_results().pop().unwrap();
        draft.undo_result(&undo);
        assert_eq!(
            draft.setup.roster, before,
            "Undo removes all three copies together"
        );
        page.edit_draft(|draft| draft.count(&row, 1));
        page.roster_act(&key, model::RosterAct::Duplicate);
        page.edit_draft(|draft| draft.side(&key, "party"));
        let slot = &mut page.draft.as_mut().unwrap().setup.roster[0];
        slot.creature = Some(EntryRef {
            id: None,
            key: None,
            link: Some("[[Hero]]".to_owned()),
        });
        assert!(
            page.party_choices("Hero")
                .iter()
                .any(|row| row.id == pc && row.in_roster)
        );
        page.set_party_member(pc, true);
        page.add_party();
        page.add_result(model::Roster::Encounter, pc);
        let draft = page.draft.as_mut().unwrap();
        assert_eq!(
            draft.setup.roster.len(),
            3,
            "a character cannot be duplicated"
        );
        draft.add(pc, true);
        let snapshot = page.snapshot.as_ref().unwrap();
        assert!(draft.validate(snapshot).unwrap_err().text.contains("Hero"));
        let summary = roster_summary(
            &draft.setup,
            &snapshot.catalogue,
            &snapshot.known_creature_names,
        );
        assert_eq!(summary.party, 1);
        let preview = &snapshot.previews[&draft.path];
        let monsters: Vec<_> = preview
            .roster
            .iter()
            .filter(|(_, p)| p.name == "Monster")
            .collect();
        assert_eq!(monsters.len(), 2, "different starts stay separate");
        assert!(monsters.iter().any(|(_, p)| {
            p.hp.as_deref()
                .is_some_and(|hp| hp.starts_with("12/") && hp.ends_with("+3"))
        }));
        let mut interrupted: Draft = serde_json::from_value(before_first_save).unwrap();
        interrupted.resume(snapshot);
        assert_eq!(interrupted.path, d.path);
        assert!(!interrupted.dirty());
        assert!(snapshot.creatures.iter().any(|c| c.id == pc && c.party));
        assert!(snapshot.templates.iter().any(|t| t.path == d.path));
        assert!(dir.path().join("Campaign.md").exists());
        let sheet = serde_json::to_string(&splat::content::character::Sheet {
            level: 3,
            ..Default::default()
        })
        .unwrap();
        for name in ["Hero", "Other"] {
            let id = if name == "Hero" { pc } else { Uuid::new_v4() };
            let text = splat::content::formats::fixture(
                &format!("{name}.md"),
                &format!(
                    "splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_external: {{provider: dndbeyond, campaign_id: '123'}}\nsplat_character: {sheet}\nsplat_creature: {{}}\n"
                ),
                "",
            )
            .unwrap();
            fs::write(dir.path().join(format!("{name}.md")), text).unwrap();
        }
        let weigh = || {
            Snapshot::load(&campaign, &[])
                .unwrap()
                .scale
                .weigh(&[], [Some(250)])
        };
        assert_eq!(weigh().rating.unwrap().budgets, [300, 450, 800]);
        let path = dir.path().join("Hero.md");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            text.replacen("splat_schema: 2", "splat_schema: [", 1),
        )
        .unwrap();
        let unreadable = weigh();
        assert_eq!(
            (unreadable.xp, unreadable.rating.clone()),
            (250, None),
            "{unreadable:?}"
        );
        fs::write(&path, text).unwrap();
        let mira = hand_member(dir.path(), "Mira", "3");
        let both = Snapshot::load(&campaign, &[]).unwrap();
        let kinds: Vec<_> = both
            .creatures
            .iter()
            .filter_map(|c| c.member.clone())
            .collect();
        assert!(
            kinds.contains(&splat_party::members::Source::ByHand { guest: false })
                && kinds
                    .iter()
                    .any(|k| matches!(k, splat_party::members::Source::Linked { .. })),
            "{kinds:?}"
        );
        assert_eq!(
            weigh().rating.unwrap().budgets,
            [450, 675, 1200],
            "both kinds weigh the difficulty"
        );
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            snapshot: Some(both),
            ..Default::default()
        };
        editor.new_encounter();
        editor.draft.as_mut().unwrap().setup.combat_sync = true;
        let ctx = StateContext::new();
        let party = splat_party::party::Party::default();
        let mut values = |id: Uuid| {
            let snapshot = editor.snapshot.as_ref().unwrap();
            let key = editor
                .draft
                .as_ref()
                .unwrap()
                .setup
                .roster
                .iter()
                .find(|slot| {
                    slot.creature
                        .as_ref()
                        .and_then(|r| snapshot.catalogue.resolve_ref(r).ok())
                        == Some(id)
                })
                .map(|slot| slot.key.clone())
                .unwrap();
            editor.expanded = Some(key.clone());
            editor
                .roster_view(&ctx, &party, true)
                .unwrap()
                .rows
                .into_iter()
                .find(|row| row.key == key)
                .and_then(|row| row.form)
                .map(|form| form.values.len())
        };
        assert_eq!(
            (values(pc), values(mira)),
            (Some(0), Some(2)),
            "only the linked copy's HP waits for D&D Beyond"
        );
    }

    fn hand_member(root: &std::path::Path, name: &str, level: &str) -> Uuid {
        let form = splat_party::members::Form {
            name: name.into(),
            level: level.into(),
            class: "Fighter".into(),
            armor_class: "16".into(),
            max_hp: "28".into(),
            initiative: "+2".into(),
            ..Default::default()
        };
        let (path, text) = splat_party::members::new_note(&form).unwrap();
        fs::create_dir_all(root.join(splat_party::members::FOLDER)).unwrap();
        fs::write(root.join(&path), &text).unwrap();
        Entry::parse(&path, &text).unwrap().id
    }

    #[test]
    fn a_party_made_by_hand_weighs_and_begins_a_fight() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaign = campaign(dir.path());
        campaign.dndbeyond_campaign_id = None;
        let ana = hand_member(dir.path(), "Ana", "3");
        let bex = hand_member(dir.path(), "Bex", "3");
        let text = fs::read_to_string(dir.path().join("Characters/Ana.md")).unwrap();
        let retired = dir.path().join("Retired/Characters");
        fs::create_dir_all(&retired).unwrap();
        for (path, text) in [
            (dir.path().join("Stray.md"), text.clone()),
            (retired.join("Cal.md"), text.clone()),
            (
                retired.join("Dee.md"),
                text.replace("level: 3", "level: three"),
            ),
        ] {
            fs::write(
                path,
                text.replace(&ana.to_string(), &Uuid::new_v4().to_string()),
            )
            .unwrap();
        }
        let monster = creature(dir.path(), "Monster", false);
        let scout = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Scout.md",
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {scout}\nsplat_kind: creature\nsplat_name: Scout\nsplat_creature: {{cr_text: '1'}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n"), "").unwrap(),
        )
        .unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let party: Vec<_> = snapshot
            .creatures
            .iter()
            .filter(|c| c.party)
            .map(|c| c.id)
            .collect();
        assert_eq!(party, [ana, bex], "the party made by hand");
        assert_eq!(
            snapshot
                .scale
                .party
                .keys()
                .copied()
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([ana, bex]),
            "the party that weighs the difficulty, with no copy outside the folder"
        );
        assert_eq!(
            snapshot
                .scale
                .weigh(&[], [Some(250)])
                .rating
                .unwrap()
                .budgets,
            [300, 450, 800]
        );
        let mut scouts = Draft::new();
        scouts.add(scout, false);
        scouts.setup.roster[0].count = RowCount::new(3);
        let weighed = roster_difficulty(
            &scouts.setup,
            &snapshot.catalogue,
            &snapshot.known_creature_names,
            &snapshot.scale,
            None,
        );
        assert_eq!(weighed.rating.map(|rating| rating.xp), Some(600));
        assert_eq!(snapshot.after_add(&scouts.setup, scout), "XP 800 · High");
        assert_eq!(snapshot.after_add(&Setup::default(), scout), "XP 200 · Low");
        assert_eq!(
            roster_summary(
                &scouts.setup,
                &snapshot.catalogue,
                &snapshot.known_creature_names
            )
            .text(),
            "3 × Scout"
        );
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            snapshot: Some(snapshot),
            ..Default::default()
        };
        editor.new_encounter();
        let draft = editor.draft.as_mut().unwrap();
        assert_eq!(
            draft.setup.roster.len(),
            2,
            "a new fight starts with the party"
        );
        draft.add(monster, false);
        draft.name = "Ambush".into();
        draft.save(&campaign, &[]).unwrap();
        let mut run = editor.start_run(&campaign, &[]).unwrap();
        let first = &run.state().participants[0];
        assert_eq!(
            (
                first.name.as_str(),
                first.max_hp,
                first.hp(),
                first.armor_class,
                first.initiative_bonus
            ),
            ("Ana", Some(28), Some(28), Some(16), Some(2))
        );

        use crate::encounter_run::Command;
        for index in 0..run.state().participants.len() {
            let total = 20 - i64::try_from(index).unwrap();
            run.apply(Command::Initiative(index, Some(total))).unwrap();
        }
        run.apply(Command::Begin).unwrap();
        let runs = dir.path().join("Runs");
        fs::create_dir_all(&runs).unwrap();
        run.configure_storage(campaign.id, &runs, Default::default())
            .unwrap();
        run.apply(Command::Damage(0, 21)).unwrap();
        let now = run.party_now();
        let mut party = splat_party::party::Party::default();
        party
            .by_hand
            .sync(Some((campaign.id, dir.path().to_path_buf())));
        let glance = party.glances(&now).into_iter().find(|g| g.name == "Ana");
        assert_eq!(
            glance.map(|g| g.hp),
            Some(Some(7)),
            "the bar and the tile show the fight's HP"
        );
        run.apply(Command::End("Won".into())).unwrap();
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        let summary = crate::encounter_run::fight_summary(&path, campaign.id).unwrap();
        assert!(
            summary
                .rows
                .iter()
                .any(|row| row.id == ana && row.player && row.hp == Some(7)),
            "the summary names her as a player at 7 HP: {:?}",
            summary.rows
        );
        let values = crate::encounter_run::party_at_end(&path, campaign.id).unwrap();
        assert_eq!(values.get(&ana), Some(&(7, 0)), "her HP at the end");
        editor.carry = Some(crate::encounter_run::Carry {
            rest_order: 0,
            from: "Ambush".into(),
            full: false,
            values,
            missing: Vec::new(),
        });
        let mut second = editor.start_run(&campaign, &[]).unwrap();
        assert_eq!(
            second
                .state()
                .participants
                .iter()
                .find(|p| p.definition.id == ana)
                .and_then(|p| p.hp()),
            Some(7),
            "a second fight starts her at 7"
        );
        let rested = crate::encounter_run::Carry {
            rest_order: 1,
            from: "the long rest".into(),
            full: true,
            values: Default::default(),
            missing: Vec::new(),
        };
        second
            .apply(Command::Health(1, Some(13), Some(28)))
            .unwrap();
        second.switch_setup_session(Some(&rested));
        assert_eq!(second.state().participants[0].hp(), Some(28));
        assert_eq!(second.state().participants[1].hp(), Some(13));
        assert_eq!(second.undo_label(), "Undo: change starting HP");
        second.undo();
        assert_eq!(second.state().participants[0].hp(), Some(7));
        assert_eq!(second.state().participants[1].hp(), Some(13));

        let draft = editor.draft.as_mut().unwrap();
        draft.setup.roster[0].initial.insert("hp".into(), 7.into());
        draft.save(&campaign, &[]).unwrap();
        let mut fixed = editor.start_run(&campaign, &[]).unwrap();
        fixed.switch_setup_session(Some(&rested));
        assert_eq!(fixed.state().participants[0].hp(), Some(7));
        assert_eq!(fixed.step_count(), 0);
    }
    #[test]
    fn editing_preserves_notes_unknown_fields_and_detects_external_changes() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut d = Draft::new();
        d.source.push_str("## DM notes\nKeep this text.\n");
        d.setup
            .extra
            .insert("phases".into(), yaml("[{key: arrival, custom: kept}]"));
        d.save(&campaign, &[]).unwrap();
        let id = Entry::parse(&d.path, &d.text().unwrap()).unwrap().id;
        d.name = "Renamed".into();
        d.save(&campaign, &[]).unwrap();
        let saved = fs::read_to_string(dir.path().join(&d.path)).unwrap();
        assert!(saved.contains("## DM notes\nKeep this text."));
        assert_eq!(Entry::parse(&d.path, &saved).unwrap().id, id);
        assert_eq!(
            Draft::open(dir.path(), &d.path).unwrap().setup.extra,
            d.setup.extra
        );
        let external = format!("{saved}\nExternal edit\n");
        fs::write(dir.path().join(&d.path), &external).unwrap();
        d.name = "Blocked".into();
        assert!(d.save(&campaign, &[]).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join(&d.path)).unwrap(),
            external
        );
        assert!(d.dirty());
    }
    #[test]
    fn the_loot_field_owns_a_plain_loot_list_and_leaves_any_other_alone() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut d = Draft::new();
        d.body.loaded("Read this.");
        d.loot = vec!["30 gp".into(), "Roll 2× gems".into()];
        d.save(&campaign, &[]).unwrap();
        let saved = fs::read_to_string(dir.path().join(&d.path)).unwrap();
        assert!(
            saved.contains("Read this.\n\n## Loot\n\n- 30 gp\n- Roll 2× gems\n"),
            "{saved}"
        );
        let reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(
            (reopened.body.as_str(), reopened.loot.join("\n").as_str()),
            ("Read this.", "30 gp\nRoll 2× gems")
        );
        assert!(!reopened.dirty());
        let mixed = saved.replace("- 30 gp\n", "In the chest:\n- 30 gp\n");
        fs::write(dir.path().join(&d.path), &mixed).unwrap();
        let mut reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert!(!reopened.loot_owned);
        assert!(reopened.body.contains("In the chest:"));
        reopened.body.own(|text| text.push_str("\nMore."));
        reopened.save(&campaign, &[]).unwrap();
        let saved = fs::read_to_string(dir.path().join(&d.path)).unwrap();
        assert!(
            saved.contains("In the chest:\n- 30 gp\n- Roll 2× gems\nMore."),
            "{saved}"
        );
        let middle = saved
            .replace("In the chest:\n", "")
            .replace("\nMore.", "\n\n## Tactics\n\nHide.");
        fs::write(dir.path().join(&d.path), &middle).unwrap();
        let mut reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert!(reopened.loot_owned);
        reopened.loot.push("A map".into());
        reopened.save(&campaign, &[]).unwrap();
        let saved = fs::read_to_string(dir.path().join(&d.path)).unwrap();
        assert!(
            saved.contains("## Loot\n\n- 30 gp\n- Roll 2× gems\n- A map\n\n## Tactics\n\nHide."),
            "{saved}"
        );
        let twice = saved.replace("Hide.", "Hide.\n\n## Loot\n\n- A second list");
        fs::write(dir.path().join(&d.path), &twice).unwrap();
        assert!(!Draft::open(dir.path(), &d.path).unwrap().loot_owned);
        fs::write(dir.path().join(&d.path), &saved).unwrap();
        let mut typed = Draft::open(dir.path(), &d.path).unwrap();
        typed.body.loaded("## Loot\n\nIn the chest: a map");
        assert!(
            typed
                .save(&campaign, &[])
                .unwrap_err()
                .into_text()
                .contains("Loot heading")
        );
    }

    #[test]
    fn a_body_is_replaced_and_the_frontmatter_stays() {
        let text = "---\nsplat_name: A\nsplat_note: \"a\\n---b\"\n---\n\nOld words.\n";
        assert_eq!(
            with_body(text, "New words."),
            "---\nsplat_name: A\nsplat_note: \"a\\n---b\"\n---\n\nNew words.\n"
        );
        assert_eq!(with_body("no frontmatter", "New"), "no frontmatter");
    }

    #[test]
    fn invalid_roster_and_missing_creature_cannot_overwrite_saved_encounter() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = creature(dir.path(), "Monster", false);
        let mut d = Draft::new();
        d.add(id, false);
        d.save(&campaign, &[]).unwrap();
        let saved = d.baseline.clone().unwrap();
        d.setup.roster.push(d.setup.roster[0].clone());
        assert!(d.save(&campaign, &[]).is_err());
        d.setup.roster.pop();
        d.setup.roster[0].initial.insert("hp".into(), (-1).into());
        assert!(d.save(&campaign, &[]).is_err());
        d.setup.roster[0].initial.clear();
        d.setup.roster[0].side = "missing".into();
        assert!(d.save(&campaign, &[]).is_err());
        d.body.loaded("Open with the owl");
        d.setup.roster[0]
            .overrides
            .insert("note".into(), "Limp".into());
        d.groups.push(GroupDraft::for_encounter(d.id));
        let mut page = loaded_editor(&campaign, d);
        page.edit_group_at(model::GroupAt::Owned(0), |group| {
            group.notes("Arrive on turn two")
        });
        page.new_creature();
        page.edit_creature(forms::CreatureField::Hp, "2d");
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        page.recover(&mut drafts, |_, _| Default::default());
        let mut page = Encounters {
            active: Some(campaign.clone()),
            snapshot: page.snapshot.take(),
            ..Default::default()
        };
        drafts.restart();
        page.recover(&mut drafts, |_, _| Default::default());
        assert_eq!(page.creature_view().unwrap().hp, "2d");
        assert_eq!(
            page.owned_groups(&StateContext::new()).unwrap().cards[0]
                .fields
                .notes
                .snapshot
                .words
                .as_ref(),
            "Arrive on turn two"
        );
        let mut d = page.draft.unwrap();
        assert_eq!(d.body.as_str(), "Open with the owl");
        assert_eq!(
            d.setup.roster[0]
                .overrides
                .get("note")
                .and_then(Value::as_str),
            Some("Limp")
        );
        assert_eq!(d.setup.roster[0].side, "missing");
        assert_eq!(fs::read_to_string(dir.path().join(&d.path)).unwrap(), saved);
        d.groups.clear();
        d.setup.roster[0].side = "enemies".into();
        fs::remove_file(dir.path().join("Monster.md")).unwrap();
        assert!(d.save(&campaign, &[]).is_err());
        assert_eq!(fs::read_to_string(dir.path().join(&d.path)).unwrap(), saved);
    }

    #[test]
    fn integrity_d8_a_moved_encounter_keeps_the_draft_and_identity() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = creature(dir.path(), "Monster", false);
        let mut draft = Draft::new();
        draft.add(id, false);
        draft.save(&campaign, &[]).unwrap();
        let old = draft.path.clone();
        let moved = "Encounters/Moved.md";
        fs::rename(dir.path().join(&old), dir.path().join(moved)).unwrap();
        draft.body.loaded("My unsaved draft");
        draft.save(&campaign, &[]).unwrap();
        assert_eq!(draft.path, moved);
        assert!(!dir.path().join(old).exists());
        assert!(
            fs::read_to_string(dir.path().join(moved))
                .unwrap()
                .contains("My unsaved draft")
        );
    }

    #[test]
    fn integrity_d8_a_changed_encounter_compares_and_keeps_unknown_fields() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut draft = Draft::new();
        draft.add(creature(dir.path(), "Monster", false), false);
        draft.save(&campaign, &[]).unwrap();
        let path = dir.path().join(&draft.path);
        let external = fs::read_to_string(&path)
            .unwrap()
            .replace("splat_schema:", "tags: [DM]\nsplat_schema:");
        draft.body.loaded("My words");
        let draft = serde_json::to_value(draft).unwrap();
        fs::write(&path, &external).unwrap();
        let mut draft: Draft = serde_json::from_value(draft).unwrap();
        draft.resume(&Snapshot::load(&campaign, &[]).unwrap());
        assert!(draft.save(&campaign, &[]).is_err());
        assert_eq!(
            draft.recovery.change.as_ref().unwrap().text.as_deref(),
            Some(external.as_str())
        );
        let change = draft.recovery.accept().unwrap();
        draft.source = change.text.clone().unwrap();
        draft.baseline = change.text;
        draft.save(&campaign, &[]).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("tags: [DM]") && saved.contains("My words"));

        fs::remove_file(&path).unwrap();
        draft.body.loaded("My later words");
        assert!(draft.save(&campaign, &[]).is_err());
        assert!(draft.recovery.file_gone());
        let name = draft.name.clone();
        let mut editor = loaded_editor(&campaign, draft);
        let ctx = StateContext::new();
        let view = editor.encounter_disk().expect("the gone file's conflict");
        assert!(view.disk.is_none());
        assert_eq!(view.lose, "Remove encounter and lose draft");
        editor.encounter_disk_choice(&ctx, &campaign, &[], crate::design::DraftChoice::Discard);
        assert!(editor.draft.is_none());
        let lines = editor.list_footer(&crate::design::outcome::PaneFrame::new());
        let removed = lines
            .iter()
            .find(|line| line.words == format!("Removed “{name}” and discarded its draft."))
            .expect("the result names the encounter and what was lost");
        let undo = removed.press_undo().expect("its Undo");
        assert_eq!(
            removed.undo.as_ref().map(|undo| undo.label.as_str()),
            Some(format!("Undo remove {name}").as_str())
        );
        editor.footer_press(&ctx, undo, &campaign, &Campaigns::default());
        let back = editor
            .draft
            .as_ref()
            .expect("Undo remove gives the draft back");
        assert_eq!(back.body.as_str(), "My later words");
        assert!(editor.discarded.is_none());
        assert!(!path.exists(), "nothing was written");
    }

    #[test]
    fn fmt_f2_creature_editor_preserves_words_outside_the_hp_cell() {
        let dir = tempfile::tempdir().unwrap();
        let text = crate::library::note_text("Wolf", "creature", None)
            .replace("| Hit Points |  |", "| Hit Points | 22 (4d8 + 4) |")
            .replace("| Armor Class |  |", "| Armor Class | 13 |")
            .replace("## Actions", "%% My comment %%\n\n## Actions")
            .replace('\n', "\r\n");
        fs::write(dir.path().join("Wolf.md"), &text).unwrap();
        let mut editor =
            CreatureEditor::open(dir.path(), "Wolf.md", forms::CreatureField::Hp).unwrap();
        editor.fields.hp = "23".into();
        editor.save(dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("Wolf.md")).unwrap(),
            text.replace("\r\n", "\n")
                .replace("| Hit Points | 22", "| Hit Points | 23")
        );
    }

    #[test]
    fn integrity_d8_creature_drafts_follow_moves_and_compare_edits() {
        let dir = tempfile::tempdir().unwrap();
        creature(dir.path(), "Monster", false);
        let mut editor =
            CreatureEditor::open(dir.path(), "Monster.md", forms::CreatureField::Hp).unwrap();
        fs::rename(dir.path().join("Monster.md"), dir.path().join("Moved.md")).unwrap();
        editor.fields.hp = "19".into();
        editor.save(dir.path()).unwrap();
        assert_eq!(editor.path, "Moved.md");
        let outside = format!(
            "{}\nDM's words",
            fs::read_to_string(dir.path().join("Moved.md")).unwrap()
        );
        fs::write(dir.path().join("Moved.md"), &outside).unwrap();
        editor.fields.hp = "20".into();
        assert!(editor.save(dir.path()).is_err());
        assert_eq!(
            editor.recovery.change.as_ref().unwrap().text.as_deref(),
            Some(outside.as_str())
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Moved.md")).unwrap(),
            outside
        );
    }
    #[test]
    fn unselected_library_creatures_are_not_offered() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut document = CampaignDocument::load(&campaign).unwrap();
        document.selections.clear();
        document.save().unwrap();
        let local = creature(dir.path(), "Local", false);
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(snapshot.creatures.len(), 1);
        assert_eq!(snapshot.creatures[0].id, local);
    }
    #[test]
    fn creatures_show_campaign_ownership_and_omit_the_main_source() {
        let (dir, campaign) = temp_campaign(campaign);
        let hero = creature(dir.path(), "Hero", true);
        let local = creature(dir.path(), "Local", false);
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let source = |id: Uuid| {
            snapshot
                .creatures
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .source
                .as_deref()
        };
        assert_eq!(source(hero), None);
        assert_eq!(source(local), Some("Campaign"));
        let builtin = crate::content_workspace::builtin_manifest().id;
        let main: Vec<_> = snapshot
            .creatures
            .iter()
            .filter(|creature| snapshot.catalogue.entries[&creature.id].owner == builtin)
            .collect();
        assert!(!main.is_empty());
        assert!(main.iter().all(|creature| creature.source.is_none()));
    }
    #[test]
    fn dm_run_requires_saved_current_template_and_protects_its_memory_state() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = creature(dir.path(), "Hero", true);
        let mut draft = Draft::new();
        draft.add(id, true);
        let mut editor = editor_with_draft(&campaign, draft);
        assert!(editor.start_run(&campaign, &[]).is_err());
        editor.draft.as_mut().unwrap().setup.roster[0].count = RowCount::new(2);
        editor.draft.as_mut().unwrap().save(&campaign, &[]).unwrap();
        let path = dir.path().join(&editor.draft.as_ref().unwrap().path);
        let original = fs::read_to_string(&path).unwrap();
        let character = fs::read_to_string(dir.path().join("Hero.md")).unwrap();
        let run = editor.start_run(&campaign, &[]).unwrap();
        assert_eq!(
            run.participant_count(),
            1,
            "a party row brings one character"
        );
        assert!(!editor.dirty());
        editor.run = Some(run);
        assert!(editor.dirty());
        assert!(editor.has_run());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(
            fs::read_to_string(dir.path().join("Hero.md")).unwrap(),
            character
        );
        editor.run.as_mut().unwrap().hurt_for_test(0, 3, "Prone");
        let run = editor.run.as_ref().unwrap();
        let (stats, combat) = (run.participant_stats(0), run.combat_state_for_test(0));
        let technical = run.prep().1.map(str::to_owned);
        assert!(combat.0.is_some() && combat.1.contains(&"Prone".to_owned()));
        assert_ne!(run.prep().0, "The bridge groans.");
        editor
            .draft
            .as_mut()
            .unwrap()
            .body
            .loaded("The bridge groans.");
        editor.save_draft(&StateContext::new(), &campaign, &[]);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("The bridge groans.") && saved.contains("Hero"));
        let run = editor.run.as_ref().unwrap();
        assert_eq!(run.prep().0, "The bridge groans.");
        assert_eq!(run.prep().1.map(str::to_owned), technical);
        assert_eq!(run.participant_stats(0), stats);
        assert_eq!(run.combat_state_for_test(0), combat);
        assert_eq!(editor.open_fight(), OpenFight::Going);
        assert_eq!(
            editor
                .start_run(&campaign, &[])
                .err()
                .map(ActFault::into_text)
                .as_deref(),
            Some(BLOCKED_BY_RUN)
        );
        {
            use crate::encounter_run::Command;
            let run = editor.run.as_mut().unwrap();
            run.apply(Command::Initiative(0, Some(12))).unwrap();
            run.apply(Command::Begin).unwrap();
            run.apply(Command::End("Won".into())).unwrap();
            run.autosave();
        }
        assert_eq!(editor.open_fight(), OpenFight::Ended);
        let ended = editor.run().unwrap().path().unwrap().to_path_buf();
        let body = std::mem::replace(
            &mut editor.draft.as_mut().unwrap().body,
            NoteBody::new("Unsaved words."),
        );
        editor.open_run(&campaign, &[]);
        assert_eq!(
            editor.error_text(),
            Some("Save the encounter before running it.")
        );
        assert_eq!(
            editor.run().and_then(crate::encounter_run::Run::path),
            Some(ended.as_path()),
            "a refused Start keeps the ended fight open"
        );
        editor.draft.as_mut().unwrap().body = body;
        editor.open_run(&campaign, &[]);
        assert_eq!(editor.error, None);
        let next = editor.run().expect("the next fight");
        assert!(!next.ended() && next.path() != Some(ended.as_path()));
        assert!(
            crate::encounter_run::fight_summary(&ended, campaign.id)
                .unwrap()
                .ended,
            "History keeps the ended fight"
        );
        editor.run = None;
        assert!(!editor.dirty());
        fs::write(&path, format!("{original}External edit\n")).unwrap();
        assert!(editor.start_run(&campaign, &[]).is_err());
    }
    #[test]
    fn a_missing_creature_message_takes_its_tone_from_the_fault_kind() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Cinder Wolf", false);
        let mut draft = Draft::new();
        draft.add(id, false);
        draft.save(&active, &[]).unwrap();
        let old = Snapshot::load(&active, &[]).unwrap();
        let file = dir.path().join("Cinder Wolf.md");
        let original = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        let mut deleted = Snapshot::load(&active, &[]).unwrap();
        deleted.keep_known_names(&old);
        let invalid = draft.validate(&deleted).unwrap_err();
        assert_eq!(
            invalid.text,
            "Choose a replacement for the Cinder Wolf row before you save or start a fight."
        );
        assert!(invalid.tone == Tone::Warning);
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        assert_eq!(
            EditorMessage::Refused(invalid.clone()).fault(),
            EncounterFault::Invalid(invalid.text.clone())
        );
        let mut encounters = Encounters {
            snapshot: Some(deleted),
            validation_path: Some(draft.path.clone()),
            draft: Some(draft),
            ..Default::default()
        };
        encounters.start_refused(invalid.clone());
        let first = encounters.current_start_refusal().unwrap().press;
        let expected = encounters.draft.as_ref().unwrap().setup.roster[0]
            .key
            .clone();
        assert_eq!(encounters.replacement_key(first), Some(expected));
        encounters.start_refused(invalid.clone());
        assert_eq!(
            encounters.replacement_key(first),
            None,
            "a newer refusal ends the old replacement action"
        );
        let package = invalid.because(RowCause::PackageMissing {
            creature: "Cinder Wolf".into(),
            package: "Wolves".into(),
        });
        encounters.start_refused(package);
        let missing = encounters.current_start_refusal().unwrap();
        assert!(
            encounters.replacement_key(missing.press).is_none(),
            "a missing package does not request replacement"
        );
        let roster = encounters.draft.as_ref().unwrap().setup.roster.clone();
        encounters.draft.as_mut().unwrap().setup.roster.clear();
        encounters.refresh_validation_error(true);
        assert!(encounters.error.is_none());
        let mut draft = encounters.draft.take().unwrap();
        draft.setup.roster = roster;
        let broken = original.replace("splat_name: Cinder Wolf", "splat_name: [Cinder Wolf");
        fs::write(&file, broken).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let invalid = draft.validate(&snapshot).unwrap_err();
        assert!(invalid.tone == Tone::Error, "{invalid:?}");
        let unread = snapshot
            .catalogue
            .unreadable_ref(draft.setup.roster[0].creature.as_ref().unwrap());
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        assert_eq!(missing_creature_mark(unread).0, icons::ERROR);
        assert_eq!(
            EditorMessage::Refused(invalid.clone()).fault(),
            EncounterFault::Failed(invalid.text.clone())
        );
        let failed = format!("The file did not save. {}", invalid.text);
        assert_eq!(
            EditorMessage::Failed(failed.clone()).fault(),
            EncounterFault::Failed(failed)
        );
        let mut snapshot = snapshot;
        snapshot.keep_known_names(&old);
        let mut draft = draft;
        draft.setup.roster[0]
            .overrides
            .insert(Value::from("name"), Value::from("Guard"));
        let renamed = draft.validate(&snapshot).unwrap_err();
        let refusal = renamed
            .start_refusal("Bridge Ambush")
            .expect("a typed answer");
        assert_eq!(
            refusal.words().as_str(),
            "No fight started from Bridge Ambush. Splat cannot read the file of Cinder Wolf. Fix \
             Cinder Wolf in Library first.",
            "#530: the next step names the Library entry, not the row's name"
        );
        encounters.snapshot = Some(snapshot);
        encounters.draft = Some(draft);
        fs::write(&file, &original).unwrap();
        fs::write(dir.path().join("Cinder Wolf copy.md"), &original).unwrap();
        let mut snapshot = Snapshot::load(&active, &[]).unwrap();
        snapshot.keep_known_names(&old);
        let draft = encounters.draft.as_ref().unwrap();
        let invalid = draft.validate(&snapshot).unwrap_err();
        let duplicate = snapshot
            .catalogue
            .unreadable_ref(draft.setup.roster[0].creature.as_ref().unwrap());
        assert!(
            duplicate.is_some_and(|note| note.duplicate
                && note
                    .word
                    .starts_with("These two files claim to be the same entry")),
            "{invalid:?}"
        );
        assert!(invalid.tone == Tone::Warning, "{invalid:?}");
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        assert_eq!(missing_creature_mark(duplicate).0, icons::WARN);
        let refusal = invalid
            .start_refusal("Bridge Ambush")
            .expect("a typed answer");
        assert_eq!(
            (refusal.words().as_str(), refusal.tone()),
            (
                "No fight started from Bridge Ambush. Two files claim the creature Cinder Wolf. Fix \
                 Cinder Wolf in Library first.",
                Tone::Warning
            ),
            "#530: two files that claim the creature"
        );
    }

    #[test]
    fn encounter_faults_name_the_row_not_its_key() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Cinder Wolf", false);
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let new_draft = || {
            let mut draft = Draft::new();
            draft.name = "Bridge".into();
            draft.add(id, false);
            draft.add(id, false);
            draft
        };
        let draft = new_draft();
        assert!(draft.validate(&snapshot).is_ok());
        let answers = std::cell::RefCell::new(Vec::new());
        let fault = |change: &dyn Fn(&mut Draft)| {
            let mut draft = new_draft();
            change(&mut draft);
            let invalid = draft.validate(&snapshot).unwrap_err();
            let text = invalid.text.clone();
            let answer = invalid
                .start_refusal(&draft.name)
                .unwrap_or_else(|| panic!("#530: no typed Start answer for {text:?}"));
            assert!(
                answer
                    .words()
                    .as_str()
                    .starts_with("No fight started from Bridge. "),
                "#530: {:?}",
                answer.words()
            );
            answers
                .borrow_mut()
                .push(answer.words().as_str().to_owned());
            text
        };
        assert_eq!(
            fault(&|draft| draft.setup.roster[1].side = "nowhere".into()),
            "Row 2 (Cinder Wolf): its side is not in this encounter."
        );
        assert_eq!(
            fault(&|draft| {
                draft.setup.roster[1]
                    .initial
                    .insert("hp".into(), Value::from(-3));
            }),
            "Row 2 (Cinder Wolf): its starting HP must be a whole number, 0 or more."
        );
        assert_eq!(
            fault(&|draft| {
                draft.setup.roster[1]
                    .initial
                    .insert("temporary_hp".into(), Value::from("lots"));
            }),
            "Row 2 (Cinder Wolf): its starting Temporary HP must be a whole number, 0 or more."
        );
        assert_eq!(
            fault(&|draft| draft.setup.roster[1].key = draft.setup.roster[0].key.clone()),
            format!(
                "Row 2 (Cinder Wolf) shares its identity with another row, or has none. {REPAIR_IN_ENTRIES}"
            )
        );
        assert_eq!(
            fault(&|draft| draft.setup.roster[1].creature = None),
            "Row 2 (Missing creature) needs one creature or one party member."
        );
        assert_eq!(
            fault(&|draft| {
                draft.setup.roster[1].creature = None;
                draft.setup.roster[1].party_slot = Some("fighter".into());
            }),
            PARTY_FROM_CAMPAIGN
        );
        assert_eq!(
            fault(&|draft| {
                for (_, side) in draft.setup.sides.iter_mut() {
                    side.as_mapping_mut().unwrap().remove("hostile_to");
                }
            }),
            "Each side needs a list of the sides it fights."
        );
        assert_eq!(
            fault(&|draft| {
                draft.setup.roster[1]
                    .overrides
                    .insert("name".into(), Value::from("Ash"));
                draft.setup.roster[1]
                    .overrides
                    .insert("side".into(), Value::from("nowhere"));
            }),
            "Row 2 (Ash): side nowhere is not a side of this encounter."
        );
        let answers = answers.into_inner();
        for expected in [
            "No fight started from Bridge. The starting HP of the Cinder Wolf row must be a whole \
             number, 0 or more. Change the starting values of the Cinder Wolf row in the roster \
             first.",
            "No fight started from Bridge. The changed side nowhere of the Ash row is not a side \
             of this encounter. Fix the changes of the Ash row in the roster first.",
        ] {
            assert!(
                answers.iter().any(|words| words == expected),
                "{answers:#?}"
            );
        }
        let mut editor = editor_with_draft(&active, draft);
        editor.draft.as_mut().unwrap().setup.roster[1]
            .extra
            .insert("initial_presence".into(), Value::from("maybe"));
        editor.draft.as_mut().unwrap().save(&active, &[]).unwrap();
        let Err(error) = editor.start_run(&active, &[]) else {
            panic!("a fight with an unknown starting presence started");
        };
        assert_eq!(
            error.into_text(),
            "Row 2 (Cinder Wolf): Splat cannot tell if it starts in the fight."
        );
    }

    #[test]
    fn roster_faults_survive_a_row_with_missing_cells() {
        let (dir, active) = temp_campaign(campaign);
        let wolf = stat_creature(dir.path(), "Wolf", 20);
        let mut draft = Draft::new();
        draft.add(wolf, false);
        draft.save(&active, &[]).unwrap();
        let path = draft.path.clone();
        let saved = fs::read_to_string(dir.path().join(&path)).unwrap();
        let table = splat::content::list_formats::owned_table(&saved, false)
            .unwrap()
            .table;
        let row = &table.rows[0];
        let short = format!("| {} | {} |", row[0].value, row[1].value);
        let start = saved[..row[0].range.start]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let end = saved[row[0].range.start..]
            .find('\n')
            .map_or(saved.len(), |at| row[0].range.start + at);
        let mut cut = saved.clone();
        cut.replace_range(start..end, &short);
        let entry = Entry::parse(&path, &cut).unwrap();
        let faults = roster_faults(&entry, &BTreeMap::new());
        assert_eq!(faults.len(), 1, "{cut}");
    }

    #[test]
    fn iter4_b_unread_roster_blocks_direct_and_plan_starts_without_writing() {
        let (dir, active) = temp_campaign(campaign);
        let wolf = stat_creature(dir.path(), "Wolf", 20);
        let mut draft = Draft::new();
        draft.add(wolf, false);
        draft.add(wolf, false);
        draft.save(&active, &[]).unwrap();
        let path = draft.path.clone();
        let saved = fs::read_to_string(dir.path().join(&path)).unwrap();
        let owned = splat::content::list_formats::owned_table(&saved, false).unwrap();
        let row = &owned.table.rows[1];
        let mut flagged = saved.clone();
        flagged.replace_range(
            owned.cell(row, Column::Changes).unwrap().range.clone(),
            "HP lots",
        );
        flagged.replace_range(
            owned.cell(row, Column::Creature).unwrap().range.clone(),
            &format!("[[{wolf}]]"),
        );
        fs::write(dir.path().join(&path), &flagged).unwrap();
        let permissions = fs::metadata(dir.path().join(&path)).unwrap().permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(dir.path().join(&path), read_only).unwrap();
        let draft = Draft::open(dir.path(), &path).unwrap();
        let faults = roster_faults(&Entry::parse(&path, &flagged).unwrap(), &BTreeMap::new());
        assert_eq!(draft.setup.roster.len(), 1);
        assert_eq!(
            faults.iter().map(|fault| fault.before).collect::<Vec<_>>(),
            [1]
        );
        let mut editor = Encounters {
            draft: Some(draft),
            ..Default::default()
        };
        let error = editor
            .start_run(&active, &[])
            .err()
            .expect("An unread row must block Start fight")
            .into_text();
        assert!(error.contains("Wolf") && error.contains("line"), "{error}");
        editor.run_path(&path, &active, &[]);
        assert!(editor.run.is_none());
        assert!(
            editor
                .error_text()
                .is_some_and(|error| error.contains("Wolf"))
        );
        assert_eq!(fs::read_to_string(dir.path().join(&path)).unwrap(), flagged);
        fs::set_permissions(dir.path().join(&path), permissions).unwrap();
        fs::write(dir.path().join(&path), &saved).unwrap();
        editor.draft = Some(Draft::open(dir.path(), &path).unwrap());
        let run = editor.start_run(&active, &[]).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(run.path().unwrap()).unwrap()).unwrap();
        assert_eq!(saved["state"]["participants"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn opening_another_fight_reports_the_ended_fights_close_failure() {
        let (_dir, campaign) = temp_campaign(campaign);
        let (first, _) = paused_run(&campaign, "Ford");
        let (next, _) = paused_run(&campaign, "Bridge");
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            ..Default::default()
        };
        editor.open_saved_run(&first, &campaign);
        let run = editor.run_mut().unwrap();
        run.apply(crate::encounter_run::Command::End("Won".into()))
            .unwrap();
        run.error = Some("Earlier command".into());
        run.fail_next_restore();
        editor.open_saved_run(&next, &campaign);
        let words = editor.error_text().unwrap();
        assert!(
            words.contains(first.file_name().unwrap().to_str().unwrap())
                && words.contains("displaced.json")
                && words.contains("Compare the two files.")
                && editor.run().unwrap().ended(),
            "ended fight close failure: {words}"
        );
    }

    #[test]
    fn history_never_takes_the_live_slot_or_writes_the_saved_run() {
        let (dir, campaign) = temp_campaign(campaign);
        let wolf = stat_creature(dir.path(), "Wolf", 20);
        let mut draft = Draft::new();
        draft.add(wolf, false);
        draft.save(&campaign, &[]).unwrap();
        let template = draft.path.clone();
        let mut editor = editor_with_draft(&campaign, draft);
        let ended = editor.start_run(&campaign, &[]).unwrap();
        let path = ended.path().unwrap().to_path_buf();
        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        saved["state"]["phase"] = serde_json::json!({"Ended": {"outcome": "Won"}});
        saved["state"]["round"] = 3.into();
        let bytes = serde_json::to_vec_pretty(&saved).unwrap();
        fs::write(&path, &bytes).unwrap();
        editor.open_saved_run(&path, &campaign);
        assert!(!editor.has_run());
        assert!(editor.go_to_run.is_none());
        assert!(editor.history_read.as_ref().unwrap().summary.ended);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let fact = || {
            crate::encounter_run::Run::open(&path, campaign.id)
                .unwrap()
                .timeline_fact()
        };
        let mut later = fact();
        later.id = uuid::Uuid::new_v4();
        let mut played = crate::timeline::Book::default();
        played.open(Some(dir.path()));
        played.record_run(&fact(), None, true);
        played.record_run(&later, None, true);
        editor.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        editor.note_run_facts();
        let facts = editor.saved_runs_revision();
        editor.note_run_facts();
        assert_eq!(
            editor.saved_runs_revision(),
            facts,
            "no change, no new revision"
        );
        editor.follow_continue_rule(&played);
        assert_eq!(
            editor.history_blocked,
            Some(crate::encounter_run::CONTINUE_LATER)
        );
        let mut taken = saved.clone();
        taken["id"] = serde_json::json!(later.id);
        fs::write(&path, serde_json::to_vec_pretty(&taken).unwrap()).unwrap();
        editor.read_runs_again(&campaign);
        editor.note_run_facts();
        assert_ne!(
            editor.saved_runs_revision(),
            facts,
            "the run list read again is new facts"
        );
        let history_id = |editor: &mut Encounters, played: &mut crate::timeline::Book| {
            let story = Story {
                events: played.run_events(),
                sessions: &Vec::new,
                planned: &Default::default(),
                revision: None,
            };
            let body = editor.ledger_data(&story);
            let model::Body::Ledger(ledger) = &**body else {
                panic!("expected history")
            };
            let row = ledger
                .history
                .sessions
                .iter()
                .flat_map(|(_, runs)| runs)
                .find(|row| row.path == path)
                .unwrap();
            row.read.as_ref().map(|read| read.id)
        };
        assert_eq!(history_id(&mut editor, &mut played), None);
        editor.open_saved_run(&path, &campaign);
        editor.follow_continue_rule(&played);
        assert_eq!(history_id(&mut editor, &mut played), Some(later.id));
        assert_eq!(
            editor.history_blocked, None,
            "the run now at this path is the fight played last"
        );
        fs::write(&path, &bytes).unwrap();
        editor.snapshot = None;

        editor.note_run_facts();
        let no_run = editor.saved_runs_revision();
        editor.run = Some(editor.start_run(&campaign, &[]).unwrap());
        editor.note_run_facts();
        assert_ne!(
            editor.saved_runs_revision(),
            no_run,
            "an open run's facts are over the list"
        );
        let open = editor.saved_runs_revision();
        let made = crate::encounter_run::TIMELINE_FACTS.with(std::cell::Cell::get);
        for _ in 0..3 {
            editor.note_run_facts();
        }
        assert_eq!(
            (
                editor.saved_runs_revision(),
                crate::encounter_run::TIMELINE_FACTS.with(std::cell::Cell::get)
            ),
            (open, made),
            "an unchanged poll keeps the revision and copies no fact of the run"
        );
        let current = editor.run().unwrap().live_info().unwrap().id;
        let open = editor.run().unwrap().live_info().unwrap();
        assert!(editor.open_run_is(&open));
        let mut other = open.clone();
        other.id = Some(Uuid::new_v4());
        assert!(
            !editor.open_run_is(&other),
            "another fight at the open run's path is not the open fight"
        );
        editor.open_saved_run(&path, &campaign);
        assert_eq!(editor.run().unwrap().live_info().unwrap().id, current);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        editor.run_path(&template, &campaign, &[]);
        assert_eq!(editor.error_text(), Some(BLOCKED_BY_RUN));
        assert_eq!(editor.run().unwrap().live_info().unwrap().id, current);
        assert!(
            editor.draft.is_some(),
            "a refused start must keep the editor"
        );

        editor.error = None;
        editor.continue_saved_run(&path, &campaign);
        assert_eq!(editor.error_text(), Some(BLOCKED_BY_RUN));
        assert_eq!(editor.run().unwrap().live_info().unwrap().id, current);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        editor.run = None;
        editor.go_to_run = None;
        editor.continue_saved_run(&path, &campaign);
        assert!(
            editor.error.is_none()
                && editor.go_to_run == Some(RunEntry::Open)
                && editor.history_read.is_none()
        );
        let mut timeline = crate::timeline::Book::default();
        timeline.open(Some(dir.path()));
        let answer = |editor: &mut Encounters, timeline: &mut crate::timeline::Book| {
            let run = editor.run_mut().unwrap();
            assert!(run.page.take_unend(), "Continue fight waits for the rule");
            run.unend(timeline);
        };
        answer(&mut editor, &mut timeline);
        let run = editor.run().unwrap();
        assert!(run.ended());
        assert!(run.continue_blocked.is_some_and(|reason| {
            reason.starts_with("This fight cannot go on: it is not on the Timeline")
        }));
        let reason = |editor: &Encounters| {
            editor
                .run()
                .unwrap()
                .unend_refused
                .as_ref()
                .map(|(reason, _, _)| *reason)
        };
        let event = timeline.add(crate::timeline::Kind::Event, None);
        timeline.save();
        let mut other = crate::timeline::Book::default();
        other.open(Some(dir.path()));
        other.add(crate::timeline::Kind::Event, None);
        other.save();
        timeline.event_mut(&event).unwrap().notes = "Waiting to save".into();
        timeline.touch();
        editor.continue_saved_run(&path, &campaign);
        answer(&mut editor, &mut timeline);
        assert_eq!(reason(&editor), Some(crate::encounter_run::Run::UNSETTLED));
        editor.follow_continue_rule(&timeline);
        assert_eq!(
            reason(&editor),
            Some(crate::encounter_run::Run::UNSETTLED),
            "the refresh keeps the refusal while the edit waits over the changed file"
        );
        timeline.save();
        assert!(timeline.conflict(), "a save merges nothing");
        timeline.reload_keeping_undo();
        editor.follow_continue_rule(&timeline);
        assert_eq!(
            reason(&editor),
            None,
            "the DM's choice settles it, and the answer ends"
        );
        let fight = uuid::Uuid::new_v4();
        let note = |id: uuid::Uuid, name: &str| {
            format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter\nsplat_name: {name}\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n"
            )
        };
        let index = |campaign: &crate::persistence::Campaign| {
            Some(std::sync::Arc::new(
                crate::lookup::ContentIndex::load(&[], Some(campaign)).unwrap(),
            ))
        };
        editor.continue_saved_run(&path, &campaign);
        let run = editor.run_mut().unwrap();
        run.source = fight;
        run.content = index(&campaign);
        answer(&mut editor, &mut timeline);
        let words = |editor: &Encounters| {
            editor
                .run()
                .unwrap()
                .unend_refused
                .as_ref()
                .map(|(_, _, refusal)| refusal.words().as_str().to_owned())
        };
        assert!(
            words(&editor).is_some_and(|words| words.contains("its encounter was deleted")),
            "{:?}",
            words(&editor)
        );
        editor.follow_continue_rule(&timeline);
        fs::write(
            dir.path().join("Other fight.md"),
            note(uuid::Uuid::new_v4(), "Other fight"),
        )
        .unwrap();
        editor.run_mut().unwrap().content = index(&campaign);
        editor.follow_continue_rule(&timeline);
        assert!(
            words(&editor).is_some_and(|words| words.contains("its encounter was deleted")),
            "a change to another encounter keeps the answer"
        );
        fs::write(dir.path().join("Ambush.md"), note(fight, "Ambush")).unwrap();
        editor.run_mut().unwrap().content = index(&campaign);
        editor.follow_continue_rule(&timeline);
        assert_eq!(
            words(&editor),
            None,
            "the restored encounter ends the deleted answer, with the rule's key unchanged"
        );
        let fact = editor.run().unwrap().timeline_fact();
        timeline.record_run(&fact, None, true);
        editor.continue_saved_run(&path, &campaign);
        answer(&mut editor, &mut timeline);
        let run = editor.run().unwrap();
        assert_eq!(run.continue_blocked, None);
        assert_eq!(run.path(), Some(path.as_path()));
        assert_eq!(run.state_words(false), "Round 3");
        let steps = |editor: &mut Encounters| {
            let run = editor.run_mut().unwrap();
            run.autosave();
            run.step_count()
        };
        let seen = splat_campaign::changes::Seen::begin([(
            path.parent().unwrap(),
            &splat_campaign::changes::ANY,
        )]);
        assert_eq!(steps(&mut editor), 1, "one step, which Undo takes back");
        editor.continue_saved_run(&path, &campaign);
        assert_eq!(steps(&mut editor), 1);
        let held = seen.holds();
        editor.run = None;
        assert!(
            held && !seen.holds(),
            "the open run holds its own write until close"
        );
    }

    #[test]
    fn i19_p2_missing_run_folder_clears_resume_and_reports_one_issue() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut draft = Draft::new();
        draft.add(stat_creature(dir.path(), "Wolf", 20), false);
        draft.save(&campaign, &[]).unwrap();
        let mut editor = editor_with_draft(&campaign, draft);
        let run = editor.start_run(&campaign, &[]).unwrap();
        let folder = run.path().unwrap().parent().unwrap().to_owned();
        drop(run);
        editor.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        assert_eq!(editor.paused_run_count(), 1);
        editor.set_folder(CombatFolder::Runs, "Unsaved folder");
        assert_eq!(
            editor.run_directory(&campaign).as_deref(),
            Some(folder.as_path()),
            "runs go to the folder the file names, not to an unsaved folder draft"
        );
        editor.read_runs_again(&campaign);
        assert_eq!(
            editor.paused_run_count(),
            1,
            "an unsaved folder is not read"
        );
        fs::rename(&folder, dir.path().join("Moved runs")).unwrap();
        editor.read_runs_again(&campaign);
        editor.read_runs_again(&campaign);
        assert!(editor.saved_runs().is_empty());
        assert!(editor.paused_run().is_none());
        assert_eq!(editor.paused_run_count(), 0);
        assert!(editor.error.is_none());
        let snapshot = editor.snapshot.as_ref().unwrap();
        assert!(
            matches!(
                snapshot.runs_unread,
                Some(crate::encounter_run::RunFolderFault::Missing(_))
            ),
            "{:?}",
            snapshot.runs_unread
        );
        assert!(
            !snapshot
                .issues
                .iter()
                .any(|issue| issue.contains("run folder") || issue.contains("Run folder")),
            "{:?}",
            snapshot.issues
        );
        fs::rename(dir.path().join("Moved runs"), &folder).unwrap();
        editor.read_runs_again(&campaign);
        assert_eq!(editor.paused_run_count(), 1);
        assert!(editor.snapshot.as_ref().unwrap().runs_unread.is_none());

        #[cfg(unix)]
        {
            let aside = dir.path().join("Runs aside");
            fs::rename(&folder, &aside).unwrap();
            let blocker = dir.path().join("Not a folder");
            fs::write(&blocker, "").unwrap();
            std::os::unix::fs::symlink(blocker.join("runs"), &folder).unwrap();
            let snapshot = Snapshot::load(&campaign, &[]).unwrap();
            assert!(
                matches!(
                    snapshot.runs_unread,
                    Some(crate::encounter_run::RunFolderFault::Unreadable { .. })
                ) && snapshot.runs_missing.is_none(),
                "{:?}",
                snapshot.runs_unread
            );
            fs::remove_file(&folder).unwrap();
            let snapshot = Snapshot::load(&campaign, &[]).unwrap();
            assert!(snapshot.runs_unread.is_none() && snapshot.runs_missing.is_some());
            fs::rename(&aside, &folder).unwrap();
        }
    }

    #[test]
    fn resuming_the_newest_unfinished_run_keeps_a_draft() {
        let (dir, campaign) = temp_campaign(campaign);
        let wolf = stat_creature(dir.path(), "Wolf", 20);
        let mut draft = Draft::new();
        draft.add(wolf, false);
        draft.save(&campaign, &[]).unwrap();
        let mut editor = editor_with_draft(&campaign, draft);
        let run = editor.start_run(&campaign, &[]).unwrap();
        let path = run.path().unwrap().to_path_buf();
        editor.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        assert_eq!(editor.paused_run().unwrap().path, path);
        let (id, name) = {
            let draft = editor.draft.as_ref().unwrap();
            (draft.id, draft.saved_name.clone())
        };
        let paused = |n: usize, source, standing| crate::encounter_run::SavedRunInfo {
            path: format!("copy-{n}.json").into(),
            id: Some(Uuid::new_v4()),
            source,
            encounter: name.clone(),
            label: "Round 2 · Paused".into(),
            standing,
            round: 2,
            outcome: String::new(),
            saved_at: None,
            unsent: vec![],
            seen: None,
        };
        let mut copies: Vec<_> = (0..50)
            .map(|n| paused(n, id, crate::encounter_run::Standing::Unfinished))
            .collect();
        copies.push(paused(
            50,
            Uuid::new_v4(),
            crate::encounter_run::Standing::Ended,
        ));
        let first = copies[0].path.clone();
        let read = editor.snapshot.take();
        editor.snapshot = Some(Snapshot {
            runs: runs::Rows::new(copies),
            ..Snapshot::load(&campaign, &[]).unwrap()
        });
        let before = rows_walked();
        let found = editor.unfinished_run().map(|run| run.path);
        let walked = rows_walked() - before;
        assert_eq!(found, Some(first), "the newest run of this encounter");
        assert!(
            walked <= 1,
            "the editor's head walks one run row, not every run of its name: {walked}"
        );
        editor.snapshot = read;
        editor
            .draft
            .as_mut()
            .unwrap()
            .body
            .loaded("Keep this draft");
        editor.open_saved_run(&path, &campaign);
        assert!(editor.has_run());
        assert_eq!(editor.go_to_run, Some(RunEntry::Open));
        assert!(editor.paused_run().is_none());
        assert_eq!(
            editor.draft.as_ref().unwrap().body.as_str(),
            "Keep this draft"
        );
    }

    fn slot_override(draft: &mut Draft, index: usize, text: &str) {
        draft.setup.roster[index].overrides = serde_yaml_ng::from_str(text).unwrap();
    }
    fn stat_creature(root: &std::path::Path, name: &str, hp: i64) -> Uuid {
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            root,
            &format!("{name}.md"),
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{}}\nsplat_stats:\n  max_hp: {{value: {hp}}}\n  armor_class: {{value: 13}}\n  initiative: {{value: 1}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        id
    }

    #[test]
    fn repeated_adds_keep_the_campaign_rule_and_independent_participants() {
        use crate::encounter_run::Command;
        use crate::encounter_settings::{Grouping, Options};
        use model::Roster;

        let (dir, campaign) = temp_campaign(campaign);
        let guard = stat_creature(dir.path(), "Guard", 20);
        let mut settings = Options::default();
        settings.rules.initiative.grouping = Grouping::Individual;
        let document = CampaignDocument::load(&campaign).unwrap();
        settings.save(&campaign, &document.text).unwrap();
        let mut page = loaded_editor(&campaign, Draft::new());
        page.add_result(Roster::Encounter, guard);
        page.add_result(Roster::Encounter, guard);
        let draft = page.draft.as_mut().unwrap();
        assert!(matches!(draft.setup.roster.as_slice(), [slot] if slot.count() == 2));
        draft.save(&campaign, &[]).unwrap();
        let saved = Draft::open(dir.path(), &draft.path).unwrap();
        assert_eq!(saved.setup, draft.setup);
        let mut run = page.start_run(&campaign, &[]).unwrap();
        assert_eq!(run.initiative(), &settings.rules.initiative);
        assert_eq!(run.state().participants.len(), 2);
        let keys = run.individual_roll_keys();
        assert_ne!(keys[0], keys[1]);
        run.apply(Command::RollNpcs(run.initiative().grouping))
            .unwrap();
        run.apply(Command::Begin).unwrap();
        run.apply(Command::Damage(0, 7)).unwrap();
        assert_eq!(run.state().participants[0].hp(), Some(13));
        assert_eq!(run.state().participants[1].hp(), Some(20));
    }

    #[test]
    fn overrides_save_with_the_slot_and_reach_the_run() {
        let (dir, campaign) = temp_campaign(campaign);
        let rival = stat_creature(dir.path(), "Rival", 20);
        let creature_note = fs::read_to_string(dir.path().join("Rival.md")).unwrap();
        let mut d = Draft::new();
        d.add(rival, false);
        d.add(rival, false);
        slot_override(
            &mut d,
            0,
            "{name: Captain, max_hp: {add: 10}, attack_bonus: {add: 1}, damage_bonus: {add: 1}}",
        );
        d.setup.roster[1]
            .extra
            .insert("initial_presence".into(), "absent".into());
        d.save(&campaign, &[]).unwrap();
        let opened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(opened.setup, d.setup, "the rows read as before");
        let mut d = opened;
        d.setup.roster[1].count = RowCount::new(3);
        d.setup.roster[0].key = format!("{}_1", d.setup.roster[1].key);
        d.save(&campaign, &[]).unwrap();
        let reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(reopened.setup, d.setup, "the block survives its note");
        assert!(
            fs::read_to_string(dir.path().join(&d.path))
                .unwrap()
                .contains("| Side | Count | Creature | Name | Changes | Note |")
        );
        let editor = editor_with_draft(&campaign, reopened);
        let mut run = editor.start_run(&campaign, &[]).unwrap();
        let rolls = run.individual_roll_keys();
        let apart: BTreeSet<&String> = rolls.iter().collect();
        assert_eq!(apart.len(), 4, "four participants, four rolls: {rolls:?}");
        let path = dir.path().join(&d.path);
        let text = fs::read_to_string(&path).unwrap();
        let edited = text.replace("HP +10", "HP +99");
        assert_ne!(text, edited);
        fs::write(&path, &edited).unwrap();
        run.autosave();
        let campaign_run =
            crate::encounter_run::Run::open(run.path().unwrap(), campaign.id).unwrap();
        let strip = campaign_run.strip();
        assert_eq!(strip.name, d.name);
        assert_eq!(
            run.participant_stats(0),
            ("Captain".to_owned(), Some(30), true)
        );
        assert_eq!(
            campaign_run.participant_stats(0),
            ("Captain".to_owned(), Some(30), true)
        );
        assert_eq!(
            (1..4)
                .map(|at| campaign_run.participant_stats(at))
                .collect::<Vec<_>>(),
            ["Rival 1", "Rival 2", "Rival 3"]
                .map(|name| (name.to_owned(), Some(20), false))
                .to_vec(),
            "an absent slot of three, with no change, each named apart"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Rival.md")).unwrap(),
            creature_note
        );
    }
    #[test]
    fn a_bad_override_names_its_slot_and_saves_nothing() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = stat_creature(dir.path(), "Rival", 20);
        let mut d = Draft::new();
        d.add(id, false);
        d.save(&campaign, &[]).unwrap();
        let saved = d.baseline.clone().unwrap();
        let key = d.setup.roster[0].key.clone();
        use groups::view::{ChangeEdit, ChangeHow, apply_change};
        let unfinished = ChangeEdit::How("Speed", ChangeHow::Set, None);
        apply_change(&mut d.setup.roster[0].overrides, unfinished);
        let refusal = d.save(&campaign, &[]).unwrap_err().into_text();
        assert!(refusal.contains("speed"), "{refusal}");
        apply_change(
            &mut d.setup.roster[0].overrides,
            ChangeEdit::Number("Speed", ChangeHow::Set, Ok(0)),
        );
        assert_eq!(
            d.setup.roster[0].overrides["speed"]["set"].as_i64(),
            Some(0),
            "an explicit zero is valid"
        );
        let slot = &mut d.setup.roster[0].overrides;
        assert!(
            !apply_change(slot, ChangeEdit::Number("Speed", ChangeHow::Add, Ok(5))),
            "an earlier amount cannot change Set to"
        );
        apply_change(slot, ChangeEdit::How("Attack bonus", ChangeHow::Add, None));
        apply_change(
            slot,
            ChangeEdit::Number("Attack bonus", ChangeHow::Add, Err("-".into())),
        );
        let refusal = d.save(&campaign, &[]).unwrap_err().into_text();
        assert!(
            refusal.contains("attack bonus"),
            "an unfinished amount blocks Save: {refusal}"
        );
        for (block, words) in [
            ("{hit_points: 3}", "unknown override"),
            ("{max_hp: {set: 0}}", "from 1 to"),
            ("{max_hp: {add: -20}}", "would become 0"),
            ("{attack_bonus: {set: 2}}", "attack_bonus"),
            ("{side: rivals}", "not a side of this encounter"),
        ] {
            slot_override(&mut d, 0, block);
            let error = d.save(&campaign, &[]).unwrap_err().into_text();
            assert!(
                error.starts_with("Row 1 (Rival): ")
                    && !error.contains(&key)
                    && error.contains(words),
                "{error}"
            );
        }
        slot_override(&mut d, 0, "{max_hp: {set: 5}}");
        d.setup.roster[0].initial.insert("hp".into(), 12.into());
        let error = d.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("above the changed maximum"), "{error}");
        assert_eq!(fs::read_to_string(dir.path().join(&d.path)).unwrap(), saved);
    }
    #[test]
    fn a_file_with_a_bad_override_says_which_slot_when_opened() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = stat_creature(dir.path(), "Rival", 20);
        let mut d = Draft::new();
        d.add(id, false);
        d.setup.roster[0].key = "rival_one".into();
        slot_override(&mut d, 0, "{note: Sealed}");
        d.save(&campaign, &[]).unwrap();
        let path = dir.path().join(&d.path);
        let text = format!(
            "{}\n## Splat data\n\n<!-- splat:yaml path=splat_list_data -->\n\n```yaml\nsplat_encounter:\n  slots:\n    rival_one:\n      overrides: {{level: 3}}\n```\n",
            fs::read_to_string(&path).unwrap()
        );
        fs::write(&path, text).unwrap();
        let error = Draft::open(dir.path(), &d.path).err().unwrap();
        assert!(
            error.contains("rival_one") && error.contains("unknown override"),
            "{error}"
        );
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert!(
            snapshot
                .issues
                .iter()
                .any(|issue| issue.contains("rival_one"))
        );
    }
    #[test]
    fn a_side_override_uses_the_encounters_sides_and_counts_in_its_summary() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = stat_creature(dir.path(), "Rival", 20);
        let mut d = Draft::new();
        d.add(id, false);
        slot_override(&mut d, 0, "{side: party}");
        d.save(&campaign, &[]).unwrap();
        let summary = |d: &Draft| {
            let snapshot = Snapshot::load(&campaign, &[]).unwrap();
            roster_summary(
                &d.setup,
                &snapshot.catalogue,
                &snapshot.known_creature_names,
            )
            .text()
        };
        assert_eq!(summary(&d), "1 party · Changed");
        d.setup.roster[0].overrides = Mapping::new();
        d.setup.roster[0].side = "rivals".into();
        d.setup.repeatable = true;
        d.keep_sides();
        assert_eq!(d.setup.sides["rivals"]["hostile_to"], yaml("[party]"));
        d.setup
            .sides
            .insert("rivals".into(), yaml("{hostile_to: [enemies]}"));
        d.save(&campaign, &[]).unwrap();
        let file = dir.path().join(&d.path);
        assert!(fs::read_to_string(&file).unwrap().contains("side_rules: 1"));
        let mut d = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(d.setup.sides["rivals"]["hostile_to"], yaml("[enemies]"));
        sides::set(&mut d.setup.sides, "rivals", true);
        assert_eq!(
            d.setup.sides["rivals"]["hostile_to"],
            yaml("[enemies, party]")
        );
        sides::set(&mut d.setup.sides, "rivals", false);
        d.save(&campaign, &[]).unwrap();
        Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(
            Draft::open(dir.path(), &d.path).unwrap().setup.sides["rivals"]["hostile_to"],
            yaml("[enemies]")
        );
        let mut page = editor_with_draft(&campaign, Draft::open(&campaign.path, &d.path).unwrap());
        let mut run = page.start_run(&campaign, &[]).unwrap();
        run.apply(crate::encounter_run::Command::Initiative(0, Some(10)))
            .unwrap();
        run.apply(crate::encounter_run::Command::Begin).unwrap();
        assert!(
            run.rewards().standing.is_empty(),
            "no neutral survivor on the XP line"
        );
        run.apply(crate::encounter_run::Command::Damage(0, 20))
            .unwrap();
        run.apply(crate::encounter_run::Command::End("Won".into()))
            .unwrap();
        run.save().unwrap();
        let saved = splat_session_records::rewards::checked_rewards(
            run.path().unwrap(),
            campaign.id,
            run.id(),
            None,
        )
        .unwrap();
        assert!(
            saved.downed.is_empty() && saved.standing.is_empty(),
            "no neutral award or unknown XP in session rewards"
        );
        assert_eq!(run.state().participants[0].hp(), Some(0));
        let line = "XP 0 · no foe at 0 HP";
        assert_eq!(run.rewards().xp_words(), line);
        assert_eq!(saved.xp_line(), (line.to_owned(), 0, 0));
        drop(run);
        page.draft = None;
        page.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        let book = crate::timeline::Book::default();
        let story = Story {
            events: book.run_events(),
            sessions: &Vec::new,
            planned: &Default::default(),
            revision: None,
        };
        let body = page.ledger_data(&story);
        let model::Body::Ledger(ledger) = &**body else {
            panic!("the ledger is read");
        };
        let ready = &ledger.ready[0];
        assert_eq!(
            ready.start_blocked, None,
            "Ready starts a fight whose roster has one row"
        );
        let past = &ledger.history.sessions[0].1[0];
        assert_eq!(
            past.template.as_ref().map(|(_, blocked)| *blocked),
            Some(None),
            "History starts a fight whose roster has one row"
        );
        slot_override(&mut d, 0, "{side: ' party '}");
        assert_eq!(summary(&d), "1 party · Changed");
        let wolf = stat_creature(dir.path(), "Wolf", 11);
        d.add(wolf, false);
        d.add(wolf, false);
        d.add(id, false);
        d.add(wolf, false);
        slot_override(&mut d, 4, "{name: Alpha}");
        assert_eq!(
            summary(&d),
            "1 party · 1 × Alpha (as Wolf), 1 × Rival, 2 × Wolf · Changed"
        );
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let (catalogue, known) = (&snapshot.catalogue, &snapshot.known_creature_names);
        let names: Vec<String> = d
            .setup
            .roster
            .iter()
            .filter(|slot| sides::encounter(&d.setup.sides, slot.side_now()) == Role::Foe)
            .map(|slot| {
                let entry = slot
                    .creature
                    .as_ref()
                    .and_then(|reference| catalogue.resolve_ref(reference).ok())
                    .and_then(|id| catalogue.entries.get(&id))
                    .map(|entry| &entry.entry);
                roster_name(slot, entry, known)
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert_eq!(names, ["Alpha", "Rival", "Wolf"]);
        let difficulty = crate::difficulty::Difficulty {
            unknown: 4,
            missing: Some(crate::difficulty::Missing {
                what: crate::difficulty::Unknown::Xp,
                at: vec![0, 1, 2, 3],
                names,
            }),
            ..Default::default()
        };
        let parts = roster_summary(&d.setup, catalogue, known);
        assert_eq!(
            history::Roster::new(parts.clone(), d.setup.roster.len(), &difficulty).words,
            "1 party · Alpha (as Wolf), Rival, 2 × Wolf · Changed",
            "the ledger omits single counts and combines equal wolves"
        );
        slot_override(&mut d, 2, "{note: Keeps watch}");
        let (preview, changed) = model::encounter_roster(&d.setup, catalogue, known, |_| false);
        assert_eq!(
            preview
                .iter()
                .filter(|(_, member)| member.name == "Wolf")
                .count(),
            2,
            "a note distinguishes the wolves in preparation"
        );
        assert_eq!(
            changed.ledger_text(),
            "1 party · Alpha (as Wolf), Rival, Wolf, Wolf · Changed",
            "a note distinguishes the wolves in the ledger too"
        );
        let line = |room: usize| {
            crate::difficulty::Line::roster(&difficulty, &parts)
                .fit(|text| text.chars().count() <= room)
                .unwrap()
                .text()
        };
        assert_eq!(
            line(200),
            "1 party · 1 × Alpha (as Wolf), 1 × Rival, 2 × Wolf · Changed · XP not known"
        );
        assert_eq!(
            line(56),
            "1 × Alpha (as Wolf), 1 × Rival, … · XP not known: Wolf"
        );
        let mut twins = Draft::new();
        for name in ["A", "Bat", "Wolf (as Bat)"] {
            twins.add(stat_creature(dir.path(), name, 9), false);
        }
        slot_override(&mut twins, 1, "{name: Wolf}");
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let (catalogue, known) = (&snapshot.catalogue, &snapshot.known_creature_names);
        let parts = roster_summary(&twins.setup, catalogue, known);
        assert_eq!(
            parts.text(),
            "1 × A, 1 × Wolf (as Bat), 1 × Wolf (as Bat) · Changed"
        );
        let names: Vec<String> = twins
            .setup
            .roster
            .iter()
            .map(|slot| {
                let entry = slot
                    .creature
                    .as_ref()
                    .and_then(|reference| catalogue.resolve_ref(reference).ok())
                    .and_then(|id| catalogue.entries.get(&id))
                    .map(|entry| &entry.entry);
                roster_name(slot, entry, known)
            })
            .collect();
        let difficulty = crate::difficulty::Difficulty {
            unknown: 3,
            missing: Some(crate::difficulty::Missing {
                what: crate::difficulty::Unknown::Xp,
                at: vec![0, 1, 2],
                names,
            }),
            ..Default::default()
        };
        let line = crate::difficulty::Line::roster(&difficulty, &parts);
        let cut: Vec<String> = (20..80)
            .filter_map(|room| line.fit(|text| text.chars().count() <= room))
            .map(|fitted| fitted.text())
            .filter(|text| text.starts_with("1 × A, …"))
            .collect();
        assert!(
            !cut.is_empty() && cut.iter().all(|text| text.ends_with("and 1 more")),
            "{cut:?}"
        );
        d.setup.roster.truncate(1);
        slot_override(&mut d, 0, "{side: party}");
        let editor = editor_with_draft(&campaign, Draft::open(dir.path(), &d.path).unwrap());
        assert!(editor.start_run(&campaign, &[]).is_ok());
    }
    #[test]
    fn a_linked_character_cannot_override_what_its_sheet_decides() {
        let (dir, campaign) = temp_campaign(campaign);
        let hero = creature(dir.path(), "Hero", true);
        let mut d = Draft::new();
        d.add(hero, true);
        for block in ["{max_hp: {set: 9}}", "{conditions: [Prone]}"] {
            slot_override(&mut d, 0, block);
            let error = d.save(&campaign, &[]).unwrap_err().into_text();
            assert!(error.contains("D&D Beyond"), "{error}");
        }
        slot_override(&mut d, 0, "{note: Sealed}");
        d.save(&campaign, &[]).unwrap();
    }
    #[test]
    fn a_changed_override_changes_the_roster_fingerprint_and_none_leaves_it_alone() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = stat_creature(dir.path(), "Rival", 20);
        let mut d = Draft::new();
        d.add(id, false);
        d.save(&campaign, &[]).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let digest = |setup: &Setup| {
            let slots: Vec<_> = setup
                .roster
                .iter()
                .map(|slot| {
                    let resolved = snapshot
                        .catalogue
                        .resolve_ref(slot.creature.as_ref().unwrap())
                        .unwrap();
                    let fields = serde_yaml_ng::to_value(slot).unwrap();
                    (resolved, fields.as_mapping().unwrap().clone())
                })
                .collect();
            let placements: Vec<_> = slots.iter().map(|(id, slot)| (*id, slot)).collect();
            splat::content::overrides::roster_fingerprint(&placements).unwrap()
        };
        let plain = digest(&d.setup);
        let written = serde_yaml_ng::to_string(&d.setup).unwrap();
        assert!(
            !written.contains("overrides"),
            "a slot with none writes none: {written}"
        );
        slot_override(&mut d, 0, "{max_hp: {add: 10}}");
        let first = digest(&d.setup);
        assert_ne!(plain, first);
        slot_override(&mut d, 0, "{max_hp: {add: 11}}");
        assert_ne!(first, digest(&d.setup));
        slot_override(&mut d, 0, "{name: Captain}");
        assert_ne!(plain, digest(&d.setup));
        d.setup.roster[0].overrides.clear();
        assert_eq!(plain, digest(&d.setup));
    }
    #[test]
    fn combat_sync_is_on_unless_an_encounter_says_off() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = creature(dir.path(), "Hero", true);
        let mut draft = Draft::new();
        draft.add(id, true);
        assert!(draft.setup.combat_sync);
        draft.save(&campaign, &[]).unwrap();
        let path = dir.path().join(&draft.path);
        assert!(!fs::read_to_string(&path).unwrap().contains("combat_sync"));
        assert!(
            Draft::open(dir.path(), &draft.path)
                .unwrap()
                .setup
                .combat_sync
        );

        draft.setup.combat_sync = false;
        assert!(draft.dirty());
        draft.save(&campaign, &[]).unwrap();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("combat_sync: false")
        );
        assert!(
            !Draft::open(dir.path(), &draft.path)
                .unwrap()
                .setup
                .combat_sync
        );
    }
    #[test]
    fn a_synced_player_starts_from_the_sheet_and_every_other_slot_from_the_encounter() {
        let (dir, campaign) = temp_campaign(campaign);
        let hero = creature(dir.path(), "Hero", true);
        let monster = creature(dir.path(), "Monster", false);
        let mut draft = Draft::new();
        draft.add(hero, true);
        draft.add(monster, false);
        for slot in &mut draft.setup.roster {
            slot.initial.insert("hp".into(), 7.into());
        }
        draft.save(&campaign, &[]).unwrap();
        let mut editor = editor_with_draft(&campaign, draft);
        let run = editor.start_run(&campaign, &[]).unwrap();
        assert!(run.keeps_party_synced());
        assert_eq!(
            run.hp_of(0),
            Some(1),
            "the template HP stays while the setup override waits for the sheet"
        );
        assert_eq!(run.hp_of(1), Some(7));

        let draft = editor.draft.as_mut().unwrap();
        draft.setup.combat_sync = false;
        draft.save(&campaign, &[]).unwrap();
        let run = editor.start_run(&campaign, &[]).unwrap();
        assert!(!run.keeps_party_synced());
        assert_eq!(run.hp_of(0), Some(7), "with sync off, the override applies");
        assert_eq!(run.hp_of(1), Some(7));
    }
}
