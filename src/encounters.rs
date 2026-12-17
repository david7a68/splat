//! Campaign encounter templates. Runtime state is deliberately separate.
#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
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

/// Where party members come from, as both messages below say it: one literal, so their words
/// cannot drift apart.
macro_rules! from_saved_sheets {
    () => {
        "from the sheets Splat saved last."
    };
}
/// Where the Add participants pane's party members come from (the GPUI editor's help).
pub const PARTY_SOURCE: &str = concat!("Party members come ", from_saved_sheets!());
/// Where an encounter that this editor cannot change is repaired.
const REPAIR_IN_ENTRIES: &str = "Repair this encounter in Library → Campaign only.";
/// An encounter whose party rows the campaign fills, which this editor and the run cannot change.
const PARTY_FROM_CAMPAIGN: &str = concat!(
    "This encounter fills some rows from the campaign’s party. Edit those rows in Library → Campaign only. This editor adds party members ",
    from_saved_sheets!()
);

/// Why an encounter cannot be saved or run, with the tone that its kind of fault takes. The tone is
/// set where the fault is found, never read back from the words.
#[derive(Clone, PartialEq)]
struct Invalid {
    text: String,
    tone: Tone,
    /// F3, R37: a required part of the encounter is missing (its name), as against a change
    /// that cannot stand. Set where the fault is found (`Invalid::missing`), never read back from
    /// the words; with the draft's origin it gives the save row's word.
    missing: bool,
    /// Roster rows whose creature is gone or cannot be read, as the roster names them: the
    /// typed cause of a refused Start (`Invalid::start_refusal`). Set where `validate` finds
    /// them, never read back from the words.
    rows: Option<RowCause>,
}

/// Why roster rows have no creature, by the shown row names or by the Library name and package
/// when the next step applies to the creature (issue #530).
#[derive(Clone, Debug, PartialEq)]
enum RowCause {
    Deleted {
        names: Vec<String>,
        first_key: String,
    },
    /// The roster rows, and the Library name of each row's unreadable file, in roster order.
    Unreadable(Vec<String>, Vec<String>),
    /// Two files claim the creature: its own name.
    Duplicate(String),
    /// The creature's package is not loaded: the creature (as the row names it) and the package.
    PackageMissing {
        creature: String,
        package: String,
    },
    /// Start's own checks (issue #530, item 4), each the typed cause of one fault `validate`
    /// finds, by the row's shown name where a row is at fault.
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
    /// Round 31 SE3, AE4 (start-fight-result-first, ruling M7): the answer to a refused Start
    /// fight from `encounter`, when its cause is a row's creature: no fight started, why, and the
    /// one next step. `None` for any other cause, which keeps its own words, and for creatures of
    /// several unreadable files, which the part's cause names one at a time.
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

    /// The typed cause of this fault, for Start's answer (issue #530).
    fn because(mut self, cause: RowCause) -> Self {
        self.rows = Some(cause);
        self
    }

    /// A required part is missing.
    fn missing(text: &str) -> Self {
        Self {
            missing: true,
            // R37: a missing part's tone, the one its diagnosis gives the save row's word.
            tone: Tone::Warning,
            ..Self::from(text)
        }
    }

    /// The save row's typed diagnosis of this fault. Its tone is the fault's (R41): a deleted
    /// creature is a thing that is gone, a warning; an unreadable one or a change that cannot
    /// stand is an error.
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

/// `Copy N` from a run's list label, or `None` for the original run.
fn run_copy_word(label: &str) -> Option<String> {
    label
        .split(" · ")
        .next()
        .filter(|word| word.starts_with("Copy "))
        .map(str::to_owned)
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

/// A note's file name from its name: what a file name cannot hold becomes `-`.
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
/// The creature pane, replacement and narrow tabs as plain data, for the GPUI page.
#[path = "encounters/forms.rs"]
pub mod forms;
#[path = "encounters/groups.rs"]
mod groups;
#[path = "encounters/history.rs"]
mod history;
/// The page as plain data and its acts, for the GPUI page (`src/gui/pages/encounters/`).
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
#[cfg(any(test, feature = "test-support"))]
pub use runs::{ledger_rows_walked, rows_walked};
pub use splat_session_records::saved_runs::SavedRuns;
// The one member-fault form and its row, for Arrivals in the run (Contract B, R).
use groups::GroupDraft;
pub(crate) use groups::{
    EDIT_GROUP, ENCOUNTER_DELETED, NO_MAX_HP_CAUSE, PACKAGES_LINK, member_fault,
};
pub use history::{Template, Templates};

/// Rejected input belongs to its draft. Keep the last usable number for previews
/// and Escape, but never let a command use it in place of the words on screen.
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
    /// Local only. Recovery stores these by slot key, outside the note's setup.
    #[serde(skip)]
    rejected: RejectedNumbers,
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    creature: Option<EntryRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    party_slot: Option<String>,
    side: String,
    /// The Roster's Count, 1 when it has none. Only `Slot::count` reads it (`RowCount`).
    #[serde(default, skip_serializing_if = "RowCount::is_one")]
    count: RowCount,
    controller: Value,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    initial: Mapping,
    /// Changes this slot builds in to its creature. Kept as written until a check reads them,
    /// so an error can name the slot.
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    overrides: Mapping,
    #[serde(flatten)]
    extra: Mapping,
}

/// The finder can add one more of the last creature or start a separate row.
/// A fresh copy has an id even before the catalogue has read its note.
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

/// A note link, a package key and an id can all name the same participant.
/// A draft can also point at a new id the catalogue has not read yet.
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

    /// A new creature from the finder starts on Enemies with no initiative group,
    /// starting values or other changes. Keep every row with its own settings intact.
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
    /// The party's sheets decide its starting values, and the run stays matched with them. An
    /// encounter says so only when it turns this off, so older notes do not change.
    #[serde(default = "sync_by_default", skip_serializing_if = "is_true")]
    combat_sync: bool,
    /// It stays in Ready to run after a run ends, for a fight that can happen again.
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
    /// The side the row fights on: its change's, else its own.
    fn side_now(&self) -> &str {
        self.overrides
            .get("side")
            .and_then(Value::as_str)
            .unwrap_or(&self.side)
    }
    /// How many of its creature the row brings to a fight (`RowCount::brings`): Start fight
    /// makes that many participants, as a group's member does. A party row brings one.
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
/// A table row that the parser excluded. Keep its identity beside the repair.
#[derive(Clone, Debug)]
pub struct RosterFault {
    pub name: String,
    pub line: usize,
    pub problem: String,
    /// How many read rows come before this one, so the roster shows it in its place (FC3).
    pub before: usize,
}

impl RosterFault {
    /// `<name> · line <n>: <problem>`: the one form that the encounter editor, the run setup and
    /// Save's reason give an unread roster row.
    pub fn words(&self) -> String {
        row_fault_words(&self.name, self.line, &self.problem)
    }
}

/// Save's checks of an encounter's changed groups (`owned_groups_found`): one ranked
/// diagnosis, the origin of the first group that only lacks a part, and the reason the footer
/// paints, if any (F2, R35): the first refusal that no group row or field already says.
#[derive(Clone)]
struct OwnedGroupsFound {
    found: design::save_row::Diagnosis<'static>,
    origin: Option<design::save_row::DraftOrigin>,
    footer: Option<EncounterFault>,
    /// N4: the cause that the footer's next step answers, in the words Save says it (`Group
    /// <name>: <cause>`), so the footer can leave out a stored failed-action message that only
    /// repeats it, and keep any other.
    cause: Option<String>,
}

/// N1: Save's checks of an encounter's changed groups, ranked: the first refused change outranks
/// the first missing part, whose group's origin comes with it (R37).
fn owned_groups_found(
    groups: &[GroupDraft],
    snapshot: &Snapshot,
    encounter: Uuid,
) -> OwnedGroupsFound {
    use design::save_row::Diagnosis;
    let mut incomplete = None;
    let mut incomplete_cause = None;
    // Lead ruling 1 (s30 B11 F1): the most severe refusal across the groups by the diagnosis
    // rank, then group order (`Diagnosis::outranks`; equals keep the first). Its diagnosis, its
    // typed footer and its cause are chosen together, so none comes from another group.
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
            // Save's words for it, with the refusal's kind and so its tone.
            let found = refusal.named(words.clone());
            // N2 (lead ruling, R35): a fault with a place of its own (a member's row, Belongs
            // to) keeps its cause there, and the footer always names the next step, so a blocked
            // Save has painted words whether that place is in view or not; never the cause twice.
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
                // R41: the footer says the fault in the refusal's tone.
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

/// F5: the key of the owned-group check: the campaign's read, the encounter draft, its number
/// of groups and the count of group revisions issued. Constant work per frame: no group is
/// read. Every edit of a group issues a revision (`GroupDraft::touch`), so a changed group
/// changes the key; a group added or removed changes the number.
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
    /// (frames that asked for the owned-group check, groups that the check or its key read)
    static OWNED_GROUP_WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// The next step for a group's member row that blocks Save (N2): `Fix the Cinder Wolf row of
/// Ash Hounds before you save.`
fn fix_group_row(row: &str, group: &str) -> String {
    format!(
        "Fix the {row} row of {} before you save.",
        group_words(group)
    )
}

/// A group as a sentence names it: its name, or `the new group` while it has none.
fn group_words(name: &str) -> String {
    match name.trim() {
        "" => "the new group".to_owned(),
        name => name.to_owned(),
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The error the next encounter write gives instead of writing (`fail_next_encounter_write`).
    static FAIL_NEXT_WRITE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A group's refusal as the encounter's Save says it: `Group <name>: <words>`.
fn named_group_words(name: &str, words: &str) -> String {
    match name.trim() {
        "" => words.to_owned(),
        name => format!("Group {name}: {words}"),
    }
}

/// An empty group's reason in the encounter editor: `Add a creature to <name> first.`
fn empty_group_words(name: &str) -> String {
    match name.trim() {
        "" => "Add a creature to the new group first.".to_owned(),
        name => format!("Add a creature to {name} first."),
    }
}

/// Save's reason for the encounter's unread roster rows (`reason`), as its typed diagnosis.
/// Lead ruling (s30 B11, R41): an unread roster row is a row of a file that is there and cannot
/// be read, so it is an error wherever the editor says it: Save's reason (`Invalid`), the
/// message above the roster and the row's own mark. This is the one value they read; a roster
/// row whose creature file is missing stays a warning (`missing_creature_tone`).
fn unread_rows_found(reason: String) -> design::save_row::Diagnosis<'static> {
    design::save_row::Diagnosis::refused(reason)
}

/// The tone of every place that says an unread roster row: its diagnosis's. Run setup reads it
/// too.
pub(crate) fn unread_row_tone() -> Tone {
    unread_rows_found(String::new())
        .tone()
        .unwrap_or(Tone::Error)
}

/// A roster row's fault at its place: the row's name and the file's line. Its words are the
/// shared located form (`outcome::fault_words`: `<name> · line <n>: <cause>`), as every typed
/// place gives a fault of the DM's files.
struct RowFault<'a> {
    name: &'a str,
    line: usize,
    problem: &'a str,
}

impl design::outcome::Fault for RowFault<'_> {
    /// An unread row (R41, `unread_row_tone`).
    fn severity(&self) -> design::outcome::Severity {
        design::outcome::Severity::CannotRead
    }
    fn place(&self) -> Option<design::outcome::FaultPlace<'_>> {
        Some(design::outcome::FaultPlace {
            name: self.name.into(),
            line: u32::try_from(self.line).ok(),
        })
    }
    /// The parser's words, as the reader gives them (`cause_words`).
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

/// Read rejected rows from a fresh parse, before catalogue reference resolution.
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
        // A row with missing cells is a fault too; never index past its end.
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
        // A row fault names its line itself, so it needs the words without it. Rows are read
        // from the file, never from a saved copy; `unread_notes` shows any other flag.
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

/// What the DM does about unread roster rows before a fight.
fn fix_roster_rows(count: usize) -> &'static str {
    if count == 1 {
        "Fix this roster row or remove it in Obsidian before starting the fight."
    } else {
        "Fix these roster rows or remove them in Obsidian before starting the fight."
    }
}

/// One warning for each unread line of an encounter file. When the file line follows (a roster
/// row is among them), the warning names the row and the line, and the file line holds the path.
/// Without a file line, the warning names the file.
fn unread_notes(
    path: &str,
    flags: &[splat::content::layout::Flag],
    faults: &[RosterFault],
) -> Vec<(String, Tone)> {
    flags
        .iter()
        .map(|flag| {
            let row = faults.iter().find(|fault| fault.line == flag.line);
            // R41: a flag of an unread roster row in that fault's tone; any other a warning.
            let tone = if row.is_some() {
                unread_row_tone()
            } else {
                Tone::Warning
            };
            (unread_note(path, flag, row, faults), tone)
        })
        .collect()
}

/// One flag's words (`unread_notes`).
fn unread_note(
    path: &str,
    flag: &splat::content::layout::Flag,
    row: Option<&RosterFault>,
    faults: &[RosterFault],
) -> String {
    // A flag read back from a saved copy has only its sentence, which names its line: it
    // follows the file or the row, and no line is added.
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

/// The encounter file's flags (`unread_notes`), the unread roster rows among them (`faults`) and
/// the file's path in the campaign.
struct UnreadRows {
    notes: Vec<(String, Tone)>,
    faults: usize,
    path: String,
}

/// One flag as a footer fault, and the file line the last one holds.
struct UnreadFault {
    fault: EncounterFault,
    file: Option<String>,
}

/// The encounter editor, group editor and Setup all offer the same repair links.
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

/// Show a group member or Setup roster fault with the same links as the editor.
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
    /// One fault each: an unread roster row in its error tone (`unread_row_tone`, R41), any
    /// other flag as a warning. With unread roster rows, the last fault says what to do and
    /// holds the file's line, whose path and links start at its words.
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
                    // The rows join into one sentence: each without its end mark.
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
    /// Whether this encounter was ever saved (R37): `New` from `Draft::new`, `Saved` from
    /// `Draft::open` and the first successful save. Its own fact, not `baseline`.
    #[serde(with = "recovery::Origin")]
    origin: design::save_row::DraftOrigin,
    baseline: Option<String>,
    source: String,
    name: String,
    setup: Setup,
    /// Read-aloud text and notes. Recovery keeps the words, not the typing history.
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::note"
    )]
    body: NoteBody,
    saved_name: String,
    saved_setup: Setup,
    /// The saved text, with its revision (layout PR 9b-C): `dirty` compares two revisions on a
    /// quiet frame.
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::saved"
    )]
    saved_body: Revised<String>,
    /// The last answer of the body's compare with the saved one.
    #[serde(skip)]
    same_body: KeptCompare,
    /// The note's `## Loot` list, one line each, kept apart from `body` while this owns it.
    loot: Vec<String>,
    saved_loot: Vec<String>,
    /// Whether the loot field owns the list. A section with other words in it stays in `body`,
    /// so that nothing in it is lost.
    loot_owned: bool,
    /// The heading after the note's Loot section, so a save puts the list back in its place.
    loot_before: Option<String>,
    #[serde(skip)]
    flags: Vec<splat::content::layout::Flag>,
    /// The groups that belong to this encounter. They are built here and saved with it.
    groups: Vec<GroupDraft>,
    deleted_groups: Vec<GroupDraft>,
    /// A member form that would disappear when Save moves its group.
    #[serde(skip)]
    pending_move: Option<String>,
    /// Whether those groups have been read. A new encounter has none to read.
    groups_read: bool,
    /// Each file skipped at open. These belong to this editor, independent of a Save or Undo.
    #[serde(skip)]
    group_faults: Vec<EncounterFault>,
    /// The group that takes what the search adds, by its path. With none, the roster does.
    add_to: Option<String>,
    /// A group just made, whose name takes the keyboard.
    #[serde(skip)]
    focus_group: Option<String>,
    /// The new or changed row stays pending until its roster is visible.
    #[serde(skip)]
    reveal_added: Option<String>,
    /// The last save wrote a group, even if it then stopped, so the campaign needs a new read.
    #[serde(skip)]
    groups_written: bool,
    /// Results just made (a group detached from this draft, a replacement of missing roster
    /// rows), each with what its Undo gives back. The draft keeps none: the page moves each into
    /// its store (`Encounters::record_editor_results`), which issues its order and holds it with
    /// its ticket, so an Undo applies only its own data.
    #[serde(skip)]
    new_results: Vec<DraftUndo>,
    // A side introduced by Add can be shared by later Adds. Its default belongs
    // to this draft until Save or the last row that uses it goes away on Undo.
    #[serde(skip)]
    added_sides: Mapping,
    #[serde(skip)]
    drop_refusal: Option<model::RefusedDrop>,
    /// A Save ended this draft's results (FC3: after a Save a replacement's Undo would make a
    /// draft that differs from the file while it looks like it; a removed group is written).
    #[serde(skip)]
    results_ended: bool,
    /// This draft's content, as the owner of its results: a fresh one at each open, kept by a
    /// clone, so a discarded draft and the clean draft that replaces it (same note, same `id`)
    /// never share a result.
    results_key: results_key::ResultsKey,
}
impl Draft {
    fn new() -> Self {
        let id = Uuid::new_v4();
        let name = "New encounter".to_owned();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter\nsplat_name: New encounter\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n"
        );
        Self {
            recovery: Default::default(),
            id,
            path: format!("{id}.md"),
            origin: design::save_row::DraftOrigin::New,
            baseline: None,
            source,
            name: name.clone(),
            saved_name: name,
            setup: Setup::default(),
            body: NoteBody::new(""),
            saved_setup: Setup::default(),
            saved_body: Revised::default(),
            same_body: KeptCompare::default(),
            loot: Vec::new(),
            saved_loot: Vec::new(),
            loot_owned: true,
            loot_before: None,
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
        let loot_before = splat::content::loot::heading_after(&prose);
        let list::Notes {
            body,
            loot,
            loot_owned,
        } = list::notes_and_loot(prose);
        Ok(Self {
            recovery: Default::default(),
            id: entry.id,
            path: path.into(),
            origin: design::save_row::DraftOrigin::Saved,
            baseline: Some(text.clone()),
            source: text,
            saved_name: entry.name.clone(),
            name: entry.name.clone(),
            saved_setup: setup.clone(),
            setup,
            saved_body: Revised::new(body.clone()),
            same_body: KeptCompare::default(),
            body: NoteBody::new(&body),
            saved_loot: loot.clone(),
            loot,
            loot_owned,
            loot_before,
            flags: entry.flags.clone(),
            groups: Vec::new(),
            deleted_groups: Vec::new(),
            pending_move: None,
            groups_read: false,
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
        })
    }
    /// Whether the text is the saved text: compared once per pair of revisions.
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
    /// The results made since the page last looked, handed to the page's store.
    fn take_new_results(&mut self) -> Vec<DraftUndo> {
        std::mem::take(&mut self.new_results)
    }
    /// Undo one of this draft's results, from the data its store holds with its ticket: the
    /// roster, or the removed group.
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
                // Undo of the Add that introduced a side may have removed it.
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
    /// Undo a group's removal: it comes back in its place, with its draft.
    fn undo_removed_group(&mut self, index: usize, removed: &GroupDraft) {
        // A deleted group comes back as it was deleted; a group whose file went comes back from
        // the copy kept with its result.
        let back = self
            .deleted_groups
            .iter()
            .position(|group| group.results_key() == removed.results_key())
            .map_or_else(|| removed.clone(), |at| self.deleted_groups.remove(at));
        let at = index.min(self.groups.len());
        self.groups.insert(at, back);
    }
    /// AB1: Save's reason while one of this encounter's changed groups has no members: Save
    /// checks every changed group, and refuses an empty one.
    fn empty_group_reason(&self) -> Option<String> {
        self.groups
            .iter()
            .find(|group| group.is_empty() && group.dirty())
            .map(|group| empty_group_words(&group.name()))
    }
    /// Read this encounter's own groups, once the campaign has been read.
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
    /// The group that takes what the search adds, if the DM chose one.
    /// The adds go to a group of this encounter that the DM chose (`target_group`).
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
    /// A newly made creature has its own Undo, which removes both the file and its row.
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

    /// One press can append several slots. Keep their final values, after names, counts
    /// and sides are set. Automatic starting rows never go through this path.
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
    /// The note's own words, with the loot list at their end while the field owns it.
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
    /// Write the draft: `Refused` when its check against a read made now finds a fault.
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
        // Nothing is written unless the encounter and every changed group can be.
        let mut group_texts = Vec::new();
        let mut reserved_paths = BTreeSet::from([self.path.clone()]);
        for (index, group) in self.groups.iter_mut().enumerate() {
            if group.dirty() {
                let old_path = group.path().to_owned();
                let checked = group.prepare_path(campaign, &snapshot, &files, &reserved_paths);
                // A move changes the path even if the moved file also changed on disk.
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
        // Each was checked against what is saved, and these are saved together.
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
        // A change to a group alone leaves the encounter's note as it is.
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
            // A test's failed write: the real save path, refused at its write, before the
            // baseline moves.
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
        // A group the DM gave to another encounter is no longer this one's.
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
    /// Save's and Start's check: read the campaign now and check this draft against that read.
    /// A refusal carries the read, so the page shows what the check saw (`take_refused_read`).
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
        // Catalogue checks every source generation, the campaign and its modules.
        // Only the same build can reuse the resolved selection and roster.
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
        // Issue #530 (item 4): each fault carries its typed cause, for Start's answer.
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
            // R41: in the tone of its diagnosis, as the message above the roster says it.
            return Err(Invalid {
                tone: unread_row_tone(),
                ..Invalid::from(reason).because(RowCause::RosterUnreadable(file))
            });
        }
        if self.name.trim().is_empty() {
            return Err(Invalid::missing("Enter an encounter name.").because(RowCause::Unnamed));
        }
        // The Loot list writes that section, so a second one typed in the notes would be lost.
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
            // The row's shown name, for Start's typed answer (`Rows`).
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
    /// Rows name the creature as it appears on the roster. A repair points to the Library file,
    /// even when a row has a custom name.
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

    /// A change to a stat must leave it valid for this slot's creature and starting state.
    /// `row` is the row as a message names it (`Row 2 (Cinder Wolf)`) and as Start's typed
    /// answer names it (its shown name).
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
/// A note's text with another body after its frontmatter.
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

/// A row of a mapped table: `` | ` key ` | ` value ` | ``. Returns false if it has no such row.
#[cfg(test)]
fn set_table_value(text: &mut String, key: &str, value: &str) -> bool {
    let start = format!("| ` {key} ` | ` ");
    let Some(at) = text.find(&start) else {
        return false;
    };
    let from = at + start.len();
    let Some(length) = text[from..].find(" `") else {
        return false;
    };
    text.replace_range(from..from + length, value);
    true
}

/// What the DM did with the creature open beside the roster.
enum CreatureStep {
    Close,
}

/// What the DM can change on a creature, as they typed it.
#[derive(Clone, Serialize, Deserialize)]
struct CreatureFields {
    name: String,
    hp: String,
    armor_class: String,
    /// What a roll of its initiative adds (`splat_stats.initiative`), as typed: `+2`, `-1`.
    initiative: String,
    /// Its challenge rating (`splat_creature.cr_text`), as typed: `2`, `1/4`. Its XP follows it.
    cr: String,
    /// The creature's text, a document of its own (layout PR 9b).
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::document"
    )]
    body: TextDraft,
}

/// A creature the DM made their own, open beside the roster.
#[derive(Serialize, Deserialize)]
struct CreatureEditor {
    #[serde(skip)]
    recovery: disk::Recovery,
    /// `New` for a creature the DM makes up beside the roster: it has no file until its first
    /// Save, which writes it in `MADE_UP_FOLDER` and adds it to the roster; `path` is empty
    /// until then.
    #[serde(with = "recovery::Origin")]
    origin: design::save_row::DraftOrigin,
    path: String,
    baseline: String,
    fields: CreatureFields,
    saved: CreatureFields,
    /// The last answer of the text's compare with the saved text (layout PR 9b-C): by the two
    /// drafts' revisions, so a quiet frame compares two numbers.
    #[serde(skip)]
    same_body: KeptCompare,
    #[serde(skip)]
    error: Option<String>,
    /// The field that takes the keyboard in the next frame (the pane just opened, or a
    /// roster row asked to set its CR); asking ends it.
    #[serde(skip)]
    focus: Option<forms::CreatureField>,
    /// A draft of a campaign copy of a package creature (`Make it yours`, `Set CR`): nothing is
    /// written until its Save, which writes the copy and puts it in its roster row. Closing
    /// leaves no copy and the row as it was.
    copy: Option<CreatureCopy>,
}

/// The copy a creature draft makes at its Save: the reviewed copy (`CopyPlan`), the roster row
/// it goes to (its stable key and the creature it named), the copy's id and its source's name.
#[derive(Serialize, Deserialize)]
struct CreatureCopy {
    plan: crate::content_workspace::CopyPlan,
    /// Duplicating an encounter keeps its slot keys, but gives it a different id.
    #[serde(default)]
    encounter: Option<Uuid>,
    /// A recovered draft with only the old row number must ask where the copy goes.
    #[serde(default)]
    target: CopyTarget<String>,
    was: EntryRef,
    id: Uuid,
    from: String,
}

/// The draft keeps the key. Only the view and the synchronous Save use today's position.
#[derive(Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum CopyTarget<Row> {
    Row(Row),
    NewRow,
    #[default]
    Choose,
}

impl CreatureCopy {
    fn belongs_to(&self, draft: &Draft) -> bool {
        self.encounter == Some(draft.id)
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

/// Where a creature made up beside the roster is saved, under the campaign's folder.
const MADE_UP_FOLDER: &str = "Creatures";

/// Hit points as typed, by the one check the run's Arrivals also asks (`ad_hoc::hit_points`).
fn creature_hp(text: &str) -> Result<i64, String> {
    crate::encounter_run::ad_hoc::hit_points(text)?.ok_or_else(|| "Enter the hit points.".into())
}

/// Armor class as typed, by the one check the run's Arrivals also asks (`ad_hoc::armor_class`).
fn creature_ac(text: &str) -> Result<i64, String> {
    crate::encounter_run::ad_hoc::armor_class(text)?.ok_or_else(|| "Enter the armor class.".into())
}

impl CreatureEditor {
    /// A creature the DM makes up beside the roster: no file yet, its name to type first.
    fn made_up() -> Self {
        let id = Uuid::new_v4();
        let fields = CreatureFields {
            name: String::new(),
            hp: String::new(),
            armor_class: String::new(),
            initiative: String::new(),
            cr: String::new(),
            body: TextDraft::default(),
        };
        Self {
            recovery: Default::default(),
            origin: design::save_row::DraftOrigin::New,
            path: String::new(),
            // Only its id: its first Save writes the note whole from the fields (`text`).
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

    /// The name its discard line says: what the DM typed, or `New creature`.
    fn shown_name(&self) -> String {
        match self.fields.name.trim() {
            "" => "New creature".to_owned(),
            name => name.to_owned(),
        }
    }

    /// The id of a made-up creature not saved yet.
    fn made_up_id(&self) -> Option<Uuid> {
        if self.origin != design::save_row::DraftOrigin::New || self.copy.is_some() {
            return None;
        }
        Entry::parse("new.md", &self.baseline)
            .ok()
            .map(|entry| entry.id)
    }

    /// The campaign's own creature at `path`, with `focus` taking the keyboard.
    fn open(
        root: &std::path::Path,
        path: &str,
        focus: forms::CreatureField,
    ) -> Result<Self, String> {
        let text = fs::read_to_string(note_path(root, path)?)
            .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
        Self::of_text(path, text, focus)
    }

    /// A draft of the copy `copy` will make, with `focus` taking the keyboard: no file yet.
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
    /// Whether the form holds work no file has: a changed field, or a copy not written yet (its
    /// Save makes the copy even with no field changed).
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

    /// Whether the text is the saved text: compared once per pair of revisions.
    fn body_saved(&self) -> bool {
        let saved = &self.saved.body;
        self.fields
            .body
            .same_as(saved.revision(), saved, &self.same_body)
    }
    /// The note the fields make. A made-up creature's first Save writes it whole, so every field
    /// is checked; on a note that exists (the campaign's own, or a copy's draft) only the fields
    /// the DM changed are checked and written, so a value the reader accepts and the form does not
    /// (`None`) stays as it is.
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
            // A made-up creature's first Save writes its note whole from what the DM typed.
            let mut stat_fields = Mapping::new();
            for (key, value) in stats {
                stat_fields.insert(key.into(), stat(value));
            }
            let mut creature = Mapping::new();
            if !new_cr.is_empty() {
                // Saved as a note keeps it, with its XP and proficiency bonus.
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
            // The words the CR field does not show stay (`with_challenge`).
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
    /// Write the creature. `Ok` holds a warning when the system did not confirm the write.
    fn save(
        &mut self,
        root: &std::path::Path,
    ) -> Result<splat_campaign::file_batch::FileAct<Option<String>, String>, String> {
        use splat_content_ui::file_act::save_entry;
        let text = self.text()?;
        if let Some(copy) = self.copy.as_mut() {
            // A copy's first Save: the reviewed copy, with the DM's changes, checked again
            // against its source and its place (`CopyPlan::save`).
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
            // Its first Save: a free file name from its name, in the made-up folder.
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
    /// The eligible creature behind this NPC. The search row keeps the NPC's own id.
    npc_stat: Option<Uuid>,
    unavailable: Option<String>,
    id: Uuid,
    name: String,
    lower: String,
    /// CR, HP and AC, from fields the entry already has.
    detail: String,
    /// The stat block has no hit points, so `detail` shows the `HP not set` fault.
    hp_missing: bool,
    /// The package it came from. A party copy says so in `detail` instead.
    source: Option<String>,
    party: bool,
    origin: crate::lookup::Origin,
    /// Where a party member comes from (`members::source`); `None` for any other creature.
    member: Option<splat_party::members::Source>,
    /// A party member, or a character whose sheet is on D&D Beyond. A character cannot be two
    /// participants, or an NPC's stat block.
    linked: bool,
    /// The D&D Beyond character a party copy is of.
    character: Option<String>,
    /// Habitat, type, size and the other facts that search and the filter use.
    facets: Option<Facets>,
    /// Its challenge rating as a number, for the results' CR order (`ResultSort::Cr`).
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

    /// A copy of a D&D Beyond sheet: in a fight with combat sync on, the sheet decides its HP.
    /// The one test of Begin combat (`start_run`) and the roster editor.
    pub(crate) fn synced_sheet(&self) -> bool {
        matches!(
            self.member,
            Some(splat_party::members::Source::Linked { .. })
        )
    }
}

fn continue_rule(timeline: &crate::timeline::Book, id: Uuid) -> Option<&'static str> {
    if timeline.unsaved() && timeline.moved_under_edit.is_some() {
        return Some(crate::encounter_run::Run::UNSETTLED);
    }
    crate::encounter_run::continue_blocked(timeline.events(), timeline.unreadable().is_none(), id)
}

const STILL_READING: &str = "Still reading this campaign.";
const ADD_PARTICIPANTS_FIRST: &str = "Add participants first.";

/// `changed` holds this creature's values when a slot or member changes them.
/// The creature's hit points, after its changes. None is the `HP not set` fault.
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
        // XP beside CR, as the note prints it or as its rating gives it.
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
/// The sheet of the party member in this roster slot, if the slot holds one.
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

/// The campaign's party for F1, by the ID of each copy's note, with its level from the saved
/// sheet now. A copy that cannot be read is still a member, with a level not known: its file is
/// one of this campaign's notes and holds a character sheet, but Splat cannot read its level.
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
            // Its path in the campaign: a by-hand note counts only in the by-hand folder.
            note.path.strip_prefix(&campaign.path).is_ok_and(|path| {
                fs::read_to_string(&note.path)
                    .is_ok_and(|text| splat_party::members::looks_like_member(path, &text))
            })
        })
        .map(|(id, _)| (*id, None));
    readable.chain(unreadable).collect()
}

/// The roster's difficulty: each character on the party's side by level, and each creature
/// against the party by XP. Allies on the party's side count for neither. A participant whose
/// entry is gone counts as not known. An input that is not known is named as the roster's
/// summary names it, so an opened row can say whose it is. A row counts as many times as its
/// Count, as Start fight makes that many participants.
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
                // A sheet that cannot be read keeps its file's name, as the campaign's party
                // does, so the reason can say whose level is not known.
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
        // The campaign's party stands in: its copy's name, or its file's for a copy
        // that cannot be read.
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

/// The detail part of a creature without hit points.
const HP_NOT_SET: &str = "HP not set";

/// One part of a creature's detail line, and whether it is the `HP not set` fault.
pub(crate) struct DetailPart<'a> {
    pub words: &'a str,
    pub(crate) hp_fault: bool,
}

impl DetailPart<'_> {
    /// The fault has the warning status colour, icon and words; every other part is muted.
    pub fn color(&self) -> crate::design::Color {
        if self.hp_fault {
            colors().result.warning
        } else {
            colors().muted
        }
    }
}

/// The parts of a detail line. The fault comes from the creature's data (`hp_missing`), not from
/// the words: only then is the HP slot marked. `creature_detail` writes that slot before any name
/// the DM chose (a package, an `as` name), so it is the first part with the fault's text.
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

/// The message for roster rows whose package entry was deleted: only the next act, naming or
/// counting the rows by creature. The rows themselves say the cause ([`MISSING_CREATURE`]).
/// `the 2 Cinder Wolf rows and the Goblin row`: rows named as the roster shows them, counted.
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
    // SC5, AC4: the sentence says when the replacement is needed: Save and a fight's start
    // both wait for it.
    if names.len() == 1 {
        format!("Choose a replacement for {rows} before you save or start a fight.")
    } else {
        format!("Choose replacements for {rows} before you save or start a fight.")
    }
}

/// The one distinct name shared by all rows.
fn single_name(names: &[String]) -> Option<&str> {
    let (first, rest) = names.split_first()?;
    rest.iter().all(|name| name == first).then_some(first)
}

/// The next act for rows whose creature's file cannot be read: the rows say the cause and the
/// way to the file, so this says only what waits.
fn fix_unreadable_rows(names: &[String]) -> String {
    let rows = named_rows(names);
    // Rows of one creature share its file.
    if single_name(names).is_some() {
        format!("Fix the file of {rows} before you save or start a fight.")
    } else {
        format!("Fix the files of {rows} before you save or start a fight.")
    }
}

/// The tone of a roster row whose creature is not there, and of the message that states the same
/// fault. The tone comes from the fault's kind: a file that cannot be read is an error; a deleted
/// package entry and two files that claim one identity are warnings, as Library shows them.
fn missing_creature_tone(unreadable: Option<&crate::content_workspace::UnreadableNote>) -> Tone {
    if unreadable.is_some_and(|note| !note.duplicate) {
        Tone::Error
    } else {
        Tone::Warning
    }
}

/// R41 (lead ruling, s30 B11): whether a creature reference that does not resolve names a file
/// that is there and cannot be read (unreadable, an error), as against a creature that is gone (a
/// warning). The roster's one classification (`missing_creature_tone`), which a group's members
/// share.
pub(super) fn creature_unreadable(
    catalogue: &crate::content_workspace::Catalogue,
    reference: &crate::content_workspace::EntryRef,
) -> bool {
    missing_creature_tone(catalogue.unreadable_ref(reference)) == Tone::Error
}

/// The icon and colour of that tone inside the row's muted words, as `design::message` draws it.
fn missing_creature_mark(
    unreadable: Option<&crate::content_workspace::UnreadableNote>,
) -> (&'static str, crate::design::Color) {
    match missing_creature_tone(unreadable) {
        Tone::Error => (icons::ERROR, colors().result.error),
        _ => (icons::WARN, colors().result.warning),
    }
}

/// A roster row's shown name: its creature's, the last name Splat knew for an entry that is
/// gone, or `Missing creature`. The roster's rows, its summary and its difficulty reason (FC3)
/// all name a row by this one function.
fn roster_name(
    slot: &Slot,
    definition: Option<&Entry>,
    known: &BTreeMap<String, String>,
) -> String {
    groups::shown_name(&slot.overrides, roster_base_name(slot, definition, known))
}

/// The creature's own name under a row's shown name (see `roster_name`).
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

/// A roster row's shown name (its changed name, else its creature's), as `roster_row` gives it
/// after the row's place.
fn shown_row_name(slot: &Slot, snapshot: &Snapshot) -> String {
    let definition = slot.definition(&snapshot.catalogue);
    roster_name(slot, definition, &snapshot.known_creature_names)
}

/// A roster row as the DM sees it in a message: its place in the roster and its shown name, never
/// its stored key.
fn roster_row(index: usize, slot: &Slot, snapshot: &Snapshot) -> String {
    format!("Row {} ({})", index + 1, shown_row_name(slot, snapshot))
}

/// FF8: the creature search's separation of a copied note (`Rook Ambry copy.md is now a
/// separate note.`), kept with its Undo in the page's `separations` store. Its owner is the
/// campaign and the note's new identity, and its order is issued by the store at the
/// separation. Both editors show it through the store's view. It ends when its Undo works, when
/// the file changes or goes away, and
/// a campaign switch hides it. The change's note text is behind an `Arc`: a draw copies none of
/// it.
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

/// Why the last separation, or its Undo, failed: kept with its campaign and its copy, and shown
/// only in that campaign.
#[derive(Clone, Debug)]
struct SeparationFailure {
    root: std::path::PathBuf,
    path: String,
    words: String,
}

/// A note's identity changed (a separation or its Undo): the shell reads the campaign again.
fn note_identity_changed(ctx: &StateContext) {
    ctx.set(crate::requests::ENCOUNTER_IDENTITY_CHANGED, true);
}

/// A separation's change, with the note's text before and after it.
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
    /// How often a separation's change, with its note text, was copied.
    static IDENTITY_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The replacement picker's five results for the lower-case `query`: the creatures that the
/// search finds as typed (no typo), best first in the one creature order (M3,
/// `matching::Typed::creature`) and then by origin, as the encounter search ranks them. They are
/// ranked before the five are taken, so the exact name is never left out. With no words, the
/// list's first five.
#[cfg(test)]
fn replacement_matches<'a>(creatures: &'a [Creature], query: &str) -> Vec<&'a Creature> {
    replacement_indices(creatures, query)
        .into_iter()
        .take(5)
        .map(|at| &creatures[at])
        .collect()
}

/// Rank all matches once per search. Later pages use the same ranking.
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
    // Stable: the list's order stays inside one rank and origin.
    found.sort_by_key(|&(rank, origin, _)| (rank, origin));
    found.into_iter().map(|(.., at)| at).collect()
}

// Creatures the replacement picker visited on this thread, for a test that a repaint visits
// none.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static REPLACEMENT_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Kept pickers the replacement pickers' sweep visited on this thread, for a test that it runs
// once per frame (review of PR 473, P3).

/// The replacement's result for its Undo message.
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

    /// Resolve the row when the command runs. Its position at render time
    /// may now belong to another copy of the very same creature.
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

/// The creatures a search offers: the campaign's read (`Snapshot::creatures`, by its revision),
/// all of them or only those no NPC links (a group's members).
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

/// Everything a search's ranking reads. The same key ranks the same.
#[derive(Clone, PartialEq)]
struct SearchKey {
    list: Uuid,
    unlinked: bool,
    query: String,
    filter: Filter,
    sort: ResultSort,
}

/// Name keeps the search ranking. CR and Recent use that ranking to break ties.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultSort {
    #[default]
    Name,
    Cr,
    Recent,
}

/// A search's ranking, kept for its view (the field's id) until its key changes: the creatures
/// found, in the one order, and how many match as typed (no typo).
struct SearchRanked {
    key: SearchKey,
    /// NPCs can share a stat block. A rename changes which one is on the roster.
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
                // FI5, M3: the one creature order, as Lookup and Arrivals rank its names.
                let name = typed.creature(&c.lower, crate::matching::words(&c.lower));
                Some((crate::matching::with_other(name, facts)?, at))
            })
            .collect();
        // The plain name first, so "wolf" finds Wolf before Dire Wolf. A fact match comes
        // after every name match as typed, and a typo in the name comes last. The sort is
        // stable, so the list's order stays inside each rank.
        if !parsed.words.is_empty() {
            ranked.sort_by_key(|&(rank, at)| (rank, list.creatures[at].origin));
        }
        let as_typed = ranked.iter().take_while(|(rank, _)| !rank.typo).count();
        // Keep approximate matches below matches as typed, including for Enter.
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

// Creatures the encounter search's ranking visited on this thread, for a test that a repaint
// visits none.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SEARCH_RANKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a search copied the roster's creatures for its ranking (issue #518).
    static ROSTER_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the creature filter's choices were made (issue #1149).
    pub static FILTER_CHOICES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Roster and group rows store a stat block and name. A sync copy still
/// identifies an existing row, even while neither copy can be added again.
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
    /// The name of every entry the campaign can use, in lower case: a new entry's name is
    /// checked against it (`copy_dialog::name_taken_warning`) in O(1).
    entry_names: std::collections::HashSet<String>,
    creatures: Vec<Creature>,
    npc_names: NpcNames,
    templates: Templates,
    /// Saved encounters and groups by file. The list reads only the selected note.
    previews: std::collections::HashMap<String, model::Preview>,
    issues: Vec<String>,
    /// The run settings as the file holds them. The DM's drafts are not here: they live in
    /// `Encounters::settings`, over these values.
    saved_options: crate::encounter_settings::Options,
    campaign_text: String,
    /// The saved runs as the last read of the run folder found them. Read only through
    /// `Encounters::runs_now`, which puts the open run over its own row.
    runs: runs::Rows,
    /// Pause and recovery copies consult the same index as the list.
    run_index: crate::encounter_run::RunIndex,
    /// The files of the run folder that did not read, by path, from the same read as `runs`
    /// (#1165). None of them is a run row.
    unread_files: imbl::OrdMap<std::path::PathBuf, crate::encounter_run::UnreadRunFile>,
    /// The run folder's change count when `runs` was read: when it moves (a run closed,
    /// deleted, put back, copied), the page reads the runs again (`follow_run_folder`).
    runs_seen: splat_campaign::changes::Seen,
    /// What the read this list came from was made from (`reading::Basis`): when it no longer
    /// holds, the idle page reads again (`follow_reads`). `None`: a read with no basis (a check
    /// of the files, a test's), which nothing follows.
    basis: Option<reading::Basis>,
    /// Each read of `runs` (`take_run_list`): a new revision, for `RunFacts`.
    runs_read: crate::design::memo::Revised<()>,
    /// AB1, R41: the run list could not be read, and why. The footer says it in its tone, and
    /// In progress and History say it instead of their empty states. It ends when a read
    /// succeeds.
    runs_unread: Option<crate::encounter_run::RunFolderFault>,
    /// The run folder is not there and nothing names a run, so it may never have been made. The
    /// page turns this into `runs_unread` when it has seen this campaign's folder hold runs.
    runs_missing: Option<crate::encounter_run::RunFolderFault>,
    groups: groups::GroupList,
    /// Group notes resolve links within the campaign first. A built-in creature can have
    /// the same file name as a campaign creature. Share this index across all the editors.
    group_links: content::formats::Readable,
    /// Each file of a campaign group whose id two files claim (`groups::claimed`): only the
    /// plan lists them, so a line names the files; nothing can add or edit one.
    /// What a Session plan can name of the groups (`groups::plan_offer`): resolved by id first.
    plan_groups: Vec<Arc<crate::encounter_run::RunGroup>>,
    run_creatures: OnceLock<Arc<RunCreatures>>,
    /// The party members (`members::source`) a run can let join late, from Arrivals.
    run_party: OnceLock<Arc<Vec<Arc<crate::encounter_run::RunCreature>>>>,
    /// Each creature's place in `creatures`, by id. Shared by groups and roster rows.
    by_id: OnceLock<std::collections::HashMap<Uuid, usize>>,
    /// The campaign's XP budget table and its party's levels, for each fight's difficulty.
    scale: Arc<crate::difficulty::Scale>,
}
/// Load what the Encounters page shows, for the load benchmark.
#[cfg(any(test, feature = "test-support"))]
pub fn load_for_bench(campaign: &Campaign, modules: &[Module]) -> Result<(), String> {
    Snapshot::load(campaign, modules).map(drop)
}

impl Snapshot {
    /// A refresh keeps the names of creatures the old read knew (a creature deleted since).
    fn keep_known_names(&mut self, old: &Self) {
        for (reference, name) in &old.known_creature_names {
            self.known_creature_names
                .entry(reference.clone())
                .or_insert_with(|| name.clone());
        }
    }
    /// The folder of the campaign's runs: the one the file names, never an unsaved folder
    /// draft. Every read and write of runs goes through it.
    fn runs_directory(&self, campaign: &Campaign) -> Result<std::path::PathBuf, String> {
        self.saved_options.directory(campaign)
    }
    /// Asked only on hover. Use the same party, counts and missing XP rules as the saved fight.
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
    /// Build the index once per read, in O(n). Each lookup then costs O(1).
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
    /// The creature an entry a row handed on is (`kit::drag::Entry`): the creature of its id
    /// whose file is that file, in that folder (two packages can each hold one path under one
    /// id). A heading is no creature.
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
    /// The creatures a search offers from this read: all, or only those no NPC links.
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
    /// The live run's creature menu. It shares each entry's fields until a creature joins.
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
        // Loading a group and showing its members use the same creature index.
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
        // A folder the timeline names runs in is not one that was never made.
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
    /// AB1: the one classification of a run list read, for the first load, a reload and every
    /// refresh. Runs that read replace the list. A folder known not to be there may never have
    /// been made, so it is `runs_missing` until the page knows it held runs. Any other failure
    /// (an unreadable folder or parent) is `runs_unread` until a read succeeds. The fault is
    /// said by the footer and the two lists, never again as a content issue.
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
    /// The encounters a group can belong to, in the list's order: a walk of every encounter,
    /// never for a frame (a picker searches `Templates::holding`).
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
    /// How many encounters `encounter_choices` walked: a test counts the work, not the time.
    static CHOICES_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One of a draft's own results in the editor's footer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DraftResult {
    Row,
    Group,
    Replacement,
    RemovedRow,
}

/// Whose editor result it is: the campaign, the encounter draft's content (`results_key`), its
/// kind, and the affected row or group. A move of another group keeps this group's Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EditorOwner {
    root: std::path::PathBuf,
    draft: Uuid,
    kind: DraftResult,
    slot: String,
}

design::results::result_scope!(EditorOwner, root: std::path::Path);

/// An encounter draft's result in the page's store: its owner and what its Undo gives back. The
/// data lives here, with the ticket, never beside the store in the draft: a result the body makes
/// in the frame of a press cannot be what an older result's Undo restores.
struct EditorMark {
    owner: EditorOwner,
    /// Its draft's key: the result ends when no copy of its draft is left.
    draft: results_key::KeyWatch,
    undo: DraftUndo,
}

/// The added rows may be one named creature, the party, or a named group.
#[derive(Clone)]
enum Addition {
    Named(String),
    Party,
    Group(String),
}

/// A position survives edits and removals of other rows. Prefer the next surviving
/// neighbour, then the previous one, then the old index if both have gone.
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

/// What an encounter draft's result's Undo gives back, held in the page's store with its ticket.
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
    /// A group deleted here or lost from disk.
    RemovedGroup {
        index: usize,
        group: Box<GroupDraft>,
    },
    /// A move leaves the group editable. Undo restores just its previous owner.
    MovedGroup {
        key: Uuid,
        watch: results_key::KeyWatch,
        name: String,
        from: Option<EntryRef>,
        destination: String,
    },
    /// The replacement of missing roster rows (FA2): only those rows before and after.
    Replacement {
        before: Vec<Slot>,
        after: Vec<Slot>,
        words: String,
        /// The replaced creature, as the rows named it: its Undo names it.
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

/// Row numbers belong to this frame. Match equal labels by the row's key
/// so an earlier Undo or a move cannot leave a stale number on the button.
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
    /// A row owns its result by key. The first row identifies a batch.
    fn slot(&self) -> String {
        match self {
            Self::Added { rows, .. } | Self::Replacement { after: rows, .. } => rows[0].key.clone(),
            Self::Increased { row, .. } | Self::MovedRow { row, .. } => row.key.clone(),
            Self::RemovedRow { slot, .. } => slot.key.clone(),
            Self::RemovedGroup { group, .. } => group.results_key().to_string(),
            Self::CopiedGroup { key, .. } | Self::MovedGroup { key, .. } => key.to_string(),
        }
    }
    /// Whether it still holds: a replacement ends at an edit of the replaced rows.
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
    /// Its footer line, from its own value. FF7: a group removed with its draft after its file
    /// was gone says what was lost. FB7: nothing is on disk until Save, so a removed group is a
    /// notice; a replacement is a finished change.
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
            // As a removed group member says it: nothing is on disk until Save.
            Self::RemovedRow { name, .. } => Said::new(crate::sentence!("Removed “{}”.", name))
                .undo(UndoStep::of(Verb::Remove, name.clone()).pressed_as(FooterPress::UndoEditor))
                .into(),
        }
    }
}

impl design::results::Kept for EditorMark {
    type Owner = EditorOwner;
    // Its data went: a Save, a Discard, an edit of the replaced rows, a newer result.
    // Nothing is on disk until Save.
    // Its Undo gives the draft its rows or its group back.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> EditorOwner {
        self.owner.clone()
    }
}

/// A kept result with its own Undo, on the Encounters page or in an editor's footer. Each is
/// owned by the state that holds its data (`discarded`, `discarded_group`,
/// `removed`) and ends with it (FI1, FJ4). Its footer order is issued when its action is done
/// (`stamp_kept`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum KeptResult {
    Discarded,
    GroupDiscarded,
    /// One removed group or encounter: each removed note is its own object, with its own Undo,
    /// so a removal of another note never ends this one's (AGENTS.md: one Undo per object).
    Removed(Removal),
    /// One encounter made by Duplicate, by the new note's id: its Undo removes that note while
    /// it holds the bytes Duplicate wrote (`Encounters::duplicated`).
    Duplicated(Removal),
    Ready(Removal),
    /// One creature the creature form made (`New creature`), by its id: its Undo takes it off
    /// the open roster and removes its note while it holds the bytes the Save wrote
    /// (`Encounters::made_creatures`). It shows in the list too, so a discarded encounter
    /// draft does not hide that the note is there.
    CreatureMade(Removal),
    /// `<name> draft discarded.` for the creature form (`discarded_creature`), with its Undo.
    CreatureDiscarded,
    /// `Encounter saved.` or `Group saved.` (`message`), with no Undo.
    Saved,
    /// `Run settings draft discarded.` with its Undo (`discarded_rules`): only Rules and runs
    /// shows it (`run_settings`).
    RulesDiscarded,
    /// Each folder block owns the Undo of its own discard.
    FolderDiscarded(CombatFolder),
    /// `Made <note> and put it in play.` with its Undo (`made_rule`): in Trackers and Rules
    /// and runs. It ends at its Undo, at the next note it makes and at another campaign.
    HouseRuleMade,
}

/// An immediate change in History. Undo is valid only while the new words still match.
struct KeptReady {
    name: String,
    path: String,
    act: crate::file_batch::FileAct,
}

/// A note Duplicate wrote. Undo removes it only while its bytes still match.
struct Duplicated {
    group: bool,
    path: String,
    made: splat_campaign::file_batch::FileAct<Option<String>, String>,
    name: String,
    from: String,
    groups_left: usize,
}

impl Duplicated {
    fn undo(&self, root: &std::path::Path) -> Result<Option<String>, String> {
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

/// Whose removal a `KeptResult::Removed` is: the removed note's id (`Encounters::removed`). A
/// new removal of that note replaces its result; its path is held with it, and the result ends
/// when the id or the path is in the campaign again (`end_reused_removals`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Removal(Uuid);

#[derive(Clone, Copy, PartialEq, Eq)]
enum RemovalView {
    List,
    Editor(Option<Removal>),
    Group(Option<Removal>),
}

/// Whose kept result it is: the campaign and its kind. One of each kind per campaign, as each
/// kind's data is held once (`discarded`, `deleted_run`, …). A campaign switch hides it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct KeptOwner {
    root: std::path::PathBuf,
    kind: KeptResult,
}

design::results::result_scope!(KeptOwner, root: std::path::Path);

/// A kept result in the page's store: its owner, for the footer's order and the press's ticket.
/// Its words come from the data its kind holds (`Encounters::kept_outcome`), which ends it.
struct KeptMark(KeptOwner);

impl design::results::Kept for KeptMark {
    type Owner = KeptOwner;
    // Its data was dropped by a later action (a new draft, a save, another removal).
    // A reload keeps the data it undoes (a removed file comes back only by its Undo).
    // Its Undo puts its data back; it leaves only when that worked.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> KeptOwner {
        self.0.clone()
    }
}

/// The editor and the Session plan use the same result. When the file has gone,
/// name both the removal and the discarded draft that Undo restores.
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

/// A fault on an Encounters pane, by kind: its severity and its words in one place.
#[derive(Clone, Debug, PartialEq)]
enum EncounterFault {
    /// An act failed: the system's or the check's words.
    Failed(String),
    /// R41: the campaign's run folder is not there, cannot be read, or is not set: the DM
    /// chooses another. Its words and tone come from the fault.
    RunFolder(crate::encounter_run::RunFolderFault),
    /// A copied note's separation, or its Undo, failed: the reason.
    SeparationFailed(String),
    /// A warning of a group's file that no member row states.
    FileWarning(String),
    /// Rules and runs (ruling M4): the saved runs a folder change leaves, which is why `Save run
    /// settings` waits; it carries the two move choices. A reason, so an act's answer below it
    /// never moves the choice the DM pressed.
    RunsLeft(String),
    /// A flag of the encounter's file (`unread_notes`) in its tone: an unread roster row is an
    /// error (R41, `unread_row_tone`), any other flag a warning.
    FileFlag(String, Tone),
    /// The draft cannot be saved as it is: a missing creature, an empty group. The DM fixes
    /// it in the editor.
    Invalid(String),
    /// The Encounters page waits for the previous campaign's open encounter (`show_page`).
    PreviousCampaignDraft,
    /// Start fight was refused (ruling M7): no fight started, why, and the next step, in the
    /// tone of its cause.
    StartRefused(design::results::Refusal),
}

/// The editor's message. A failed act carries only its words, so it is an error; a refusal
/// carries its check, and so the tone of its kind of fault (R41).
#[derive(Clone, Debug, PartialEq)]
enum EditorMessage {
    /// An act failed or was held (a write, a read, a held replacement): the words.
    Failed(String),
    /// The open draft's check refused it (Save, Start): the check.
    Refused(Invalid),
}

/// A read of the campaign made now, on the caller's thread, with the basis it began from.
struct FreshRead {
    snapshot: Snapshot,
    basis: reading::Basis,
}

impl FreshRead {
    fn make(campaign: &Campaign, modules: &[Module]) -> Result<Self, String> {
        // A change Splat makes while this read runs (a worker's save of a sheet) may be missing
        // from it: its basis no longer holds then, and the idle page reads again.
        let basis = reading::Basis::begin(reading::Inputs { campaign, modules });
        Ok(Self {
            snapshot: Snapshot::roster(campaign, modules)?,
            basis,
        })
    }
}

/// Why Save or Start did not act. Words are a failure. A refusal comes only from the draft's
/// check (`R`: an encounter's `Invalid`, a group's `Refusal`) of the read the act made at the
/// press (`Draft::check_now`, `GroupDraft::check_now`), and carries that read: no words become a
/// refusal, and the page needs no second read to show it (`take_refused_read`).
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

/// A test's `unwrap` says the fault, not the read.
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

    /// The footer's fault: a failed act is an error; a refusal takes its kind's tone, by the
    /// one rule for every refusal in the footer (`EncounterFault::refusal`).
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
    /// Save's refusal `words` in the tone of its diagnosis `found` (R41): the one place that
    /// turns a refusal into a footer fault, so the footer and the save row's word agree.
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

/// Words the page keeps as a string (a result's words made by the app, with the names it
/// shows) as a footer sentence: the named escape for words that are not one template.
#[allow(
    clippy::disallowed_methods,
    reason = "a kept result’s words are made by the app as a string"
)]
fn outcome_words(words: &str) -> design::outcome::Sentence {
    design::outcome::Sentence::outside(words).unwrap_or(crate::sentence!("Done."))
}

/// Only a deleted creature has a replacement button on its Start refusal.
/// A later refusal, even for a row of the same name, owns a different press.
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

/// What a press in an Encounters footer asks for. An Undo names its line by the press's ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterPress {
    Undo,
    /// The Undo of a removed group or encounter (`removals`).
    UndoRemoval,
    UndoDeletedRun,
    /// The Undo of the encounter draft's own result (`editor_results`).
    UndoEditor,
    ChooseFolder,
    ReplaceMissing(Uuid),
    EditHouseRule,
    /// The Undo of a group draft's member result (`member_results`).
    UndoMember,
    /// The Undo of a copied note's separation (`separations`).
    UndoSeparation,
    UndoPackageChoice,
    /// Rules and runs: the run folder warning's choices (ruling M4). `Save run settings` waits
    /// in its place while the folder change leaves saved runs.
    MoveRuns(design::memo::Revision),
    SaveWithoutMoving(design::memo::Revision),
    /// A run settings draft's conflict with the file: the DM keeps their values.
    KeepMine,
}

/// Whose member result it is: the campaign and the group draft's content (`results_key`). A
/// draft keeps the last action on each member, including after removal.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberOwner {
    row: Uuid,
    root: std::path::PathBuf,
    draft: Uuid,
}

design::results::result_scope!(MemberOwner, root: std::path::Path);

/// A group draft's member result in the page's store: its owner and what its Undo gives back.
/// The data lives here, with the ticket, never beside the store in the draft: a member removed
/// by the body in the frame of a press cannot be what an older result's Undo restores.
struct MemberMark {
    owner: MemberOwner,
    /// Its group draft's key: the result ends when no copy of its draft is left.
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
    /// Its footer line, from its own value.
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
    // Its data went: its member removed or changed, a newer result, a Save of the draft.
    // Nothing is on disk until Save.
    // Its Undo puts the member back in the draft.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> MemberOwner {
        self.owner.clone()
    }
}

/// What the saved runs say that a kept result reads (`timeline::fights_that_keep_hp`: which
/// fights keep their saved HP): which read of the run list it is, and the open run's own facts
/// over it (its id, and whether it is running). Its revision changes when either changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RunFacts {
    listed: Option<crate::design::memo::Revision>,
    open: Option<(Uuid, bool)>,
}

/// [`RunFacts`] with its revision, kept by the page.
struct RunFactsRevised(crate::design::memo::Revised<RunFacts>);

impl Default for RunFactsRevised {
    fn default() -> Self {
        Self(crate::design::memo::Revised::new(RunFacts {
            listed: None,
            open: None,
        }))
    }
}

/// The Session plan's fights and groups, shared, not copied (`Encounters::plan_kept`).
#[derive(Clone, Default)]
pub struct PlanKept {
    pub fights: Arc<[PlanFight]>,
    pub groups: Arc<[Arc<crate::encounter_run::RunGroup>]>,
    /// Each fight by its saved run's id, as its position in `fights` (the first fight with it):
    /// a played event's row looks its fight up (issue #1041).
    pub fight_of_run: Arc<std::collections::HashMap<Uuid, usize>>,
    /// What a plan link names over `fights` and `groups` (`PlanNames`): the Encounters list's
    /// `Planned in Session N` resolves a fight's name through it, as the plan does.
    pub names: Arc<splat_session_records::encounters::PlanNames>,
}

/// The token that makes a run the window's open run (`Run::hold_file`). Its field is private, so
/// only this module makes one: a run read only to list it (`Run::list`) cannot hold its file.
pub struct InWindow(());

/// One read supplies the fight and its rewards, including after a restart.
struct HistoryRead {
    path: std::path::PathBuf,
    summary: crate::encounter_run::FightSummary,
    rewards: splat_session_records::rewards::Rewards,
}

/// Opening a fight sets the return page once. Visiting a fight that is
/// already open leaves that page alone.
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
    /// One replacement form is open. Reuse its full ranking across repaints and pages.
    replacements: Option<(Uuid, String, Vec<usize>)>,
    /// A moved or copied row takes focus by its stable key after the list changes.
    row_focus: Option<String>,
    /// The saved-run facts that the Session plan's and the Timeline's Add results read, with
    /// their revision (`saved_runs_revision`). Noted at the end of each `poll`.
    run_facts: RunFactsRevised,
    /// The snapshot that `plan_fights` lists, as its revision: a new read or a save of an
    /// encounter makes a new snapshot revision, and so a new revision here.
    plan_fights_read: crate::design::memo::Revised<Option<Uuid>>,
    /// The Session plan's fights and groups, as `plan_fights` and `plan_groups` list them, kept
    /// by that revision (layout 11c A2a): a quiet frame copies none.
    plan_kept: crate::design::memo::Memo<
        (crate::design::memo::Revision, crate::design::memo::Revision),
        PlanKept,
    >,
    /// How often the plan's lists were listed again (a test counts them).
    plan_kept_builds: usize,
    /// What the ledger's data was last made from (`model::LedgerInputs`): its revision is the
    /// key `ledger` keeps the data by.
    ledger_inputs: crate::design::memo::Revised<Option<model::LedgerInputs>>,
    /// The ledger's data (`ledger_data`), made once for each change of its inputs. This page
    /// owns it; a new revision of `ledger_inputs` ends it.
    ledger: crate::design::memo::Memo<
        crate::design::memo::Revision,
        crate::design::memo::Revised<Arc<model::Body>>,
    >,
    /// The clock the kept ledger's age words (`Saved 5 min ago`) were made at, and the time the
    /// first of them changes: while the clock is between the two, it stays an unchanged input.
    ledger_clock: crate::encounter_run::WordsClock,
    /// The list's search: its index of the rows' names and its last result (`LedgerSearch`).
    ledger_search: model::LedgerSearch,
    /// The creature filter's choices, by the campaign read and the search they were made for
    /// (`filter_choices`).
    filter_choices: Option<((Uuid, bool), Arc<splat::content::creature_filter::Choices>)>,
    /// G118: the Ready rows' difficulty lines, by template id, each under its `Roster::key`,
    /// room, font and scale. The page owns them; a new key replaces an entry, and a template
    /// that leaves the snapshot loses its entry at the next snapshot revision.
    ready_lines: crate::difficulty::Kept<Uuid>,
    /// The snapshot revision that `ready_lines` was last trimmed to.
    ready_lines_seen: Option<Uuid>,
    /// The background read of the campaign: idle, asked for, or in flight (`reading`).
    reading: reading::Reading,
    draft: Option<Draft>,
    /// A pending roll, effect or field can be the editor’s only work. It holds Back and
    /// offers Discard, without making Save accept it. A new editor has another key.
    staged: Option<(Uuid, model::PendingChoice)>,
    search: String,
    group_finder: model::GroupFinder,
    /// The order of Add participants' results.
    result_sort: ResultSort,
    recent_creatures: Vec<Uuid>,
    /// The campaign whose run folder this page has seen hold runs, or fail to read (AB1).
    runs_known: Option<Uuid>,
    /// The editor's message: a failed act, or the open draft's last refused check. One state,
    /// so what the message is (and so its tone) is never read back from its words.
    error: Option<EditorMessage>,
    /// The typed answer to the last refused Start fight (`Invalid::start_refusal`): the draft
    /// Start checked, the typed check and the answer. Owner: that draft's last Start.
    /// It shows only while the draft is the one Start checked (the same draft, unchanged: Start
    /// runs only on a clean draft) and `error` still has the same cause. So an edit hides it
    /// and an Undo back to that draft shows it again; a new check's record (a Save, another
    /// Start: `refused`) drops it, and a reload or another campaign (`error` cleared) ends it.
    start_refused: Option<RefusedStart>,
    validation_path: Option<String>,
    /// A Save or a start was refused for the draft at `validation_path`, so its check runs again
    /// when that draft or the campaign changes. It ends with another draft.
    refusal_watch: bool,
    /// B4c: the plan refusal's check, keyed by the snapshot revision: whether the refusal for
    /// that group still stands. An unchanged campaign read does not compare the drafts.
    plan_refusal_check: Option<(PlanRefusalKey, bool)>,
    /// Test only: while set, `poll` lands no read of the campaign (a read in flight waits; a read
    /// asked for still starts), so a proof's window of unchanged frames keeps one snapshot
    /// revision.
    #[cfg(any(test, feature = "test-support"))]
    pub hold_reads: bool,
    /// Test only: while set, each read started waits to read until a test waits for it
    /// (`wait_for_load`), as a read does on a loaded computer.
    #[cfg(any(test, feature = "test-support"))]
    pub gate_reads: bool,
    /// Bumped on each frame that can change a draft (an editing input) and the frame after it,
    /// because a click's change lands late in its frame.
    edit_epoch: u64,
    edited_last_frame: bool,
    /// The snapshot revision and edit epoch of the last check. An unchanged frame with the same
    /// key does not check the draft again.
    validated: Option<(Uuid, u64)>,
    /// Save's check of the open group draft (FN5, AI2), with the snapshot revision and the
    /// draft's own revision it was made for. A frame with no change does not check again.
    group_check: Option<((Uuid, u64), Option<groups::Refusal>)>,
    /// N1: Save's checks of the open encounter's changed groups, as one ranked diagnosis with
    /// the origin of the first group that only lacks a part. Keyed by the snapshot revision and
    /// the changed groups' own revisions, so an unchanged frame does not check them again.
    owned_group_check: Option<((Uuid, Uuid, usize, u64), OwnedGroupsFound)>,
    /// The open draft's difficulty, with the snapshot revision, edit epoch and draft it was
    /// worked out for.
    difficulty: Option<((Uuid, u64, Uuid), Arc<crate::difficulty::Difficulty>)>,
    /// How often frames asked for the draft's difficulty, and how often it was worked out.
    #[cfg(any(test, feature = "test-support"))]
    difficulty_counts: (usize, usize),
    message: Option<String>,
    /// A save can open a fight or return to the plan. Show its warning across that move.
    pub write_warning: Option<String>,
    /// The draft `Discard changes` last dropped, for one step of undo.
    discarded: Option<Draft>,
    /// The rules draft that Discard set aside; its result is in `kept`
    /// (`KeptResult::RulesDiscarded`), which issued its order at the discard.
    discarded_rules: Option<settings_drafts::RulesDraft>,
    /// The open campaign's run settings drafts and their commit answers (issue #1130): the one
    /// place each lives for its whole life, reads of the campaign included. Another campaign
    /// starts empty (`reload`).
    settings: settings_drafts::SettingsDrafts,
    /// The runs the run folder draft leaves in the saved folder, for the two folders and the
    /// run list's revision they were read for (`runs_left_now`). A frame with no change reads no
    /// folder and opens no run.
    runs_left: Option<Preview>,
    /// The house rule note `Make a house rule note` made, for its Undo
    /// (`KeptResult::HouseRuleMade`).
    made_rule: Option<crate::encounter_settings::MadeRule>,
    /// Rules and runs' `Saved` (round 31 SD7, save-result-lifetime): the campaign and the rules
    /// that its last Save wrote (Save run settings, or a repair of an unread choice). Its save
    /// row says `Saved` while the form and the file still hold exactly these rules. It ends at
    /// the form's next edit, at a campaign switch, and when the file's rules change outside
    /// Splat (`run_row_of`).
    rules_saved: Option<(Uuid, crate::encounter_settings::Rules)>,
    pub saved: bool,
    run: Option<crate::encounter_run::Run>,
    /// The encounter editor's last frame found that Save would refuse its changed draft, so
    /// Ctrl+S is blocked as Save is. The editor sets it each frame it draws.
    save_refused: bool,
    /// History is a read-only snapshot and never owns the open-run slot. Its revision is one of
    /// the ledger's inputs (`LedgerInputs`); `set_history_read` is its one writer.
    history_read: crate::design::memo::Revised<Option<HistoryRead>>,
    /// A run just opened in History: the list scrolls once, so its Final state is in view.
    history_reveal: bool,
    /// Why the fight read in History cannot go on (`continue_blocked`), when it cannot.
    history_blocked: Option<&'static str>,
    /// What the rule's answers were worked out from: the Timeline's count of changes, the
    /// open run if it is ended, the ID of the fight read in History, and whether an edit waits
    /// over a file that changed on disk. Not the fight's path: another
    /// run can take the file at that path.
    continue_key: Option<(u64, Option<uuid::Uuid>, Option<uuid::Uuid>, bool)>,
    /// A run just opened, or the DM asked to go back to it from its row in the list, so the
    /// shell goes to the Run page.
    pub go_to_run: Option<RunEntry>,
    /// A creature to read beside the draft, in Lookup.
    pub peek: Option<Uuid>,
    focus_name: bool,
    focus_search: bool,
    editor_pane: EditorPane,
    expanded: Option<String>,
    group_draft: Option<GroupDraft>,
    /// The group draft `Discard changes` last dropped, for one step of undo.
    discarded_group: Option<GroupDraft>,
    /// When that discard was made, for the plan's footer order.
    /// A creature made the campaign's own, with its text open beside the roster.
    creature: Option<CreatureEditor>,
    /// The creature form `Discard creature changes` last closed, whole, for `Undo discard`. The
    /// form owns it: opening another creature form ends it.
    discarded_creature: Option<CreatureEditor>,

    /// The session the open encounter came from, which its way back returns to. The route ends
    /// when the DM leaves the editor by another way (`end_session_route`).
    pub from_session: Option<Uuid>,
    /// A new encounter joins the session's plan when it is first saved.
    plan_on_save: bool,
    pub saved_for_plan: Option<Result<String, String>>,
    /// A group's old and new name, for the notes that link it.
    pub renamed_group: Option<(String, String)>,
    /// The open group draft goes back to the session's plan when it is saved.
    group_in_plan: bool,
    pub wants_session: Option<Uuid>,
    pub wants_run_folder: bool,
    /// The run folder field takes the keyboard when it next draws: the DM pressed Edit run folder
    /// to edit it (`take_run_folder_focus`).
    run_folder_focus: bool,
    /// Where the party stands after the last fight of the session being played.
    pub carry: Option<crate::encounter_run::Carry>,
    pub deleted_run: RunDeletions,
    /// Each group and encounter `Remove` took away this visit, by the note's id, with its own
    /// Undo (`Undo remove encounter <name>`). An entry leaves when its Undo works, at a reload,
    /// and when its note's id or path is in the campaign again (`end_reused_removals`). Only a
    /// removal of the same note replaces one. Its result in `removals` ends with it
    /// (`end_gone_removals`).
    removed: std::collections::BTreeMap<Removal, groups::RemovedNote>,
    /// Each encounter Duplicate made, by its new id, until its Undo, a reload of the campaign,
    /// or a new read that no longer finds it. Its result is in `removals` with the others of
    /// one note (`end_gone_removals`).
    duplicated: std::collections::BTreeMap<Removal, Duplicated>,
    kept_ready: BTreeMap<Removal, KeptReady>,
    /// Each creature the creature form made this visit, by its id, as `duplicated` holds an
    /// encounter: until its Undo, a reload, or a read that no longer finds it.
    made_creatures: std::collections::BTreeMap<Removal, Duplicated>,
    /// The list shows all removals. Each editor shows only its duplicate
    /// and the encounter editor also shows creatures made this visit.
    removals: design::Results<KeptOwner, KeptMark>,
    removal_index: design::results::FooterIndex<(std::path::PathBuf, RemovalView)>,
    separation_names: splat_content_ui::file_act::SeparationIndex<std::path::PathBuf>,
    /// The store's revision, the held data of each other kind and the campaign at the last end
    /// of `kept` (`kept_results`): a frame where none changed ends nothing and visits no entry.
    kept_seen: Option<(design::memo::Revision, [bool; 9], std::path::PathBuf)>,
    /// Each kept result's owner and order, recorded when its action is done (`stamp_kept`); the
    /// footers show them newest first. The store itself lives as long as the page; a result
    /// leaves it when its data goes (`kept_results`): a full reload (`reload`) keeps the store
    /// but drops the removal data (a deleted run, a removed group or encounter), so those lines
    /// end; a campaign change also drops the discarded drafts and settings; an edit of a new
    /// draft drops the discard of its kind (`expire_discards`); a successful Undo takes its data
    /// back. A campaign switch hides the other campaign's lines (the owner's scope).
    kept: design::Results<KeptOwner, KeptMark>,
    package_choices: design::Results<forms::ChoiceOwner, forms::Chosen>,
    /// FF8: the creature search's separations of copied notes, each with its Undo (`Separation`).
    /// It lives with the page, so both editors show it and a reload does not drop it; the disk
    /// check ends one whose note changed (`refresh_file_results`).
    separations: design::Results<
        SeparationOwner<std::path::PathBuf>,
        Separation<std::path::PathBuf, SeparatedNote>,
    >,
    /// Why the last separation, or its Undo, failed, with its campaign and copy. A new
    /// separation or a working Undo ends it; it shows only in its campaign.
    separation_error: Option<SeparationFailure>,
    /// The count of dropped results keys at the last end of dead results (`end_dead_results`).
    dead_keys_seen: u64,
    /// Each group draft's member result (`MemberMark`), for both editors. It lives with the page,
    /// so a Discard and its Undo, which move the draft, keep the order.
    member_results: design::Results<MemberOwner, MemberMark>,
    /// Each encounter draft's own results (a removed group, a replacement), for its editor.
    editor_results: design::Results<EditorOwner, EditorMark>,
    /// The GPUI page's creature search: its ranking and its rows, kept until the ranking's key
    /// or the roster it read changes (`model::Encounters::add_view`).
    search_ranked: Option<SearchRanked>,
}
pub use splat_session_records::encounters::PlanFight;
/// What the page needs from the story: where each run's event is, and which sessions exist.
pub struct Story<'a> {
    /// The Timeline's events, with each run's looked up (`Book::events_by_run`).
    pub events: crate::timeline::RunEvents<'a>,
    /// The session notes' links (`Sessions::links`), made only when the ledger is made again:
    /// a frame whose `revision` is the kept one makes none.
    pub sessions: &'a dyn Fn() -> Vec<crate::timeline::SessionLink>,
    /// Which sessions plan each fight (`Sessions::planned`): a Ready row's `Planned in
    /// Session 4`.
    pub planned: &'a splat_session_records::encounters::PlannedIn,
    /// What the three say, as their sources' revisions: the Timeline's events
    /// (`Timeline::revision`), the Sessions folder's listing (`Sessions::notes_revision`) and
    /// its plans (`Sessions::planned`). The ledger keeps its rows by it (review of #875, #589).
    /// `None`: a story with no sources (a test's fixed lists), so what reads it is worked out
    /// on each frame.
    pub revision: Option<(
        crate::design::memo::Revision,
        u64,
        crate::design::memo::Revision,
    )>,
}
/// What the DM asked for from a row of the list. One press in a frame, so one of these.
#[derive(Clone, Debug)]
pub enum ListAction {
    Resume(RunTarget),
    ReadHistory(std::path::PathBuf),
    ContinueFight(RunTarget),
    BackToRun,
    Delete(RunTarget),
    Edit(String),
    /// Return the played encounter to Ready in place.
    KeepReady(Uuid),
    Run(String),
    OpenGroup(String),
    RemoveGroup(groups::Shown),
    RemoveEncounter(groups::Shown),
    /// Copy the selected encounter or group while it still owns this path.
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
    /// How often this thread ran an encounter draft's full check.
    static VALIDATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many result keys this thread checked (`KeyWatch::alive`).
    static KEY_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub const BLOCKED_BY_RUN: &str = "Pause or close the open fight first.";

/// A rest needs the open fight closed, even when play has paused.
pub const REST_BLOCKED_BY_RUN: &str = "Close the open fight before a rest.";
/// Start fight's hint while the open run has ended: Start closes it first.
const CLOSES_ENDED_RUN: &str =
    "Close the ended fight (History keeps it), save this encounter and start a fight.";

/// What the open run does to a new Start fight (`Encounters::open_fight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFight {
    /// No run is open.
    None,
    /// The open run has ended and closes with nothing to ask: Start fight closes it first, and
    /// History keeps it.
    Ended,
    /// The open run goes on, or asks something before it closes: it blocks Start fight.
    Going,
}
/// The open encounter's draft holds the page (the same words as its back line's reason).
const BLOCKED_BY_DRAFT: &str = design::Unsaved::Encounter.reason();
/// The rail's words for this page's drafts; the rail opens Encounters for each (FF2).
pub const ENCOUNTER_DRAFT: &str = "Encounter draft";
pub const GROUP_DRAFT: &str = "Group draft";
pub const CREATURE_DRAFT: &str = "Creature draft";
pub const RUN_SETTINGS_DRAFT: &str = "Run settings draft";
const BLOCKED_BY_CREATURE: &str = design::Unsaved::Creature.reason();
/// The key of the plan refusal's cached check: the campaign read's revision and the refused
/// group's id.
type PlanRefusalKey = (Option<Uuid>, Uuid);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// B4b N1, B4c F1: how often a draft was compared for being unsaved (`DraftOwner::unsaved`),
    /// on this thread.
    pub static PLAN_BLOCK_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a plan or run route that opens a draft got (B4 review F1): the caller gives the draft
/// its host only when it is `Opened`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanOpen {
    Opened,
    /// An unsaved draft refuses it, with that draft's reason; every draft is kept.
    Refused(&'static str),
    /// The file cannot be read; Encounters says why.
    Failed,
}

/// R38: the drafts that hold an Encounters editor's back line, from the same values that Save
/// and the replacement guards read.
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

/// Standalone unit tests have no window to supply the store.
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
            write_warning: None,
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
    /// Check a refused encounter draft again, only when it or the campaign may have changed.
    /// `edited` says whether this frame had an editing input. A check that passes clears the
    /// stored refusal; the watch stays, so an Undo that brings the fault back shows its reason
    /// again. A group draft stores no refusal: its footer reads its current check
    /// (`group_lines`).
    fn refresh_validation_error(&mut self, edited: bool) {
        let edited_before = std::mem::replace(&mut self.edited_last_frame, edited);
        if edited || edited_before {
            self.edit_epoch += 1;
        }
        let path = self.draft.as_ref().map(|draft| draft.path.as_str());
        if path != self.validation_path.as_deref() {
            // The refusal was another draft's: its words stay, as a plain failure.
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
        self.error = self
            .draft
            .as_ref()
            .and_then(|draft| draft.validate(snapshot).err())
            .map(EditorMessage::Refused);
    }
    /// Save or a start checks this draft now. A refusal starts the watch (`refused`). It stays
    /// through a later Save, so an Undo that brings the fault back says so again; another draft
    /// ends it. A group's Save also comes here, so it ends an encounter's watch; a group's
    /// refusal starts none (its footer reads its current check).
    fn watch_refusals(&mut self, path: String) {
        self.validation_path = Some(path);
        self.validated = None;
    }
    /// A failed act's words: the message says them as an error.
    fn fail(&mut self, words: impl Into<String>) {
        self.error = Some(EditorMessage::Failed(words.into()));
    }
    /// The message's words, of either kind.
    pub(crate) fn error_text(&self) -> Option<&str> {
        self.error.as_ref().map(EditorMessage::text)
    }
    /// Save's check refused the draft: the message is that refusal, and the watch starts.
    fn refused(&mut self, invalid: Invalid) {
        self.refusal_watch = true;
        self.start_refused = None;
        self.error = Some(EditorMessage::Refused(invalid));
    }
    /// An act (Save, Start) failed with `words`: an error, and no refused Start's answer stays.
    fn act_failed(&mut self, words: String) {
        self.start_refused = None;
        self.fail(words);
    }
    /// A refused Start's record: the check's, then its typed answer when its cause has one.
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

    /// Block until the load in flight has its result (its completion signal, never a clock),
    /// and hand that result to the next `poll`, which takes it as it takes any. A test's wait.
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

    /// The encounter named `from` is saved as `to`, as a save of its file puts it
    /// (`Templates::put`): a test of what one changed note costs the list.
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

    /// Give Arrivals a large catalogue without writing a folder of fixture notes.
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

    /// Issue #1048: `encounters` more encounters, each with a group of its own, and `runs` saved
    /// runs of them (every other one ended), as if the last read found them: a test of the
    /// ledger's cost at scale. Returns the new runs' ids. A second call adds new files, numbered
    /// on from the first call's, as a folder holds one file of a path.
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
                source: Some(template.id),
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

    /// An ended saved run of the encounter `name`, as if the last read found it; with `ended`
    /// false, that run is gone again.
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
                source,
                encounter: name.to_owned(),
                label: "Round 2".into(),
                standing: crate::encounter_run::Standing::Ended,
                setup: false,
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

    /// Every row with each time taken away, each effect as its plain words (rule P, X5).
    /// Returns the conditions as they were, for `simulate_conditions`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_untimed(&mut self) -> Vec<Vec<crate::encounter_run::Condition>> {
        self.run.as_mut().expect("an open run").simulate_untimed()
    }

    /// Give each row back the conditions that `simulate_untimed` returned.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_conditions(&mut self, conditions: Vec<Vec<crate::encounter_run::Condition>>) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_conditions(conditions);
    }

    /// A participant under another name. No fixture has a name this long.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_rename(&mut self, name: &str, to: &str) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_rename(name, to);
    }

    /// A read of this participant's sheet, holding its last matched damage plus `more_damage`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_read(&mut self, name: &str, more_damage: i64) {
        self.run
            .as_mut()
            .expect("an open run")
            .simulate_read(name, more_damage);
    }

    /// Show an error line. An empty message clears it.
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
    /// What the open run does to a new Start fight: the one reading of it for every Start.
    pub(crate) fn open_fight(&self) -> OpenFight {
        match &self.run {
            None => OpenFight::None,
            Some(run) if run.ended() && run.closes_without_asking() => OpenFight::Ended,
            Some(_) => OpenFight::Going,
        }
    }
    /// Close the open run when it has ended, before a new fight starts; History keeps it. A run
    /// that goes on is kept, with Start's reason.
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
    /// Identify the open copy when several unfinished runs share an encounter.
    pub fn run_copy_label(&self) -> Option<String> {
        let runs = self.runs_now();
        let run = runs.open()?;
        // A recovery copy's label starts with `Copy N`; the original has none, so the two differ.
        runs.open_has_twin()
            .then(|| run_copy_word(&run.label))
            .flatten()
    }
    /// Rules and runs holds changes.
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
    /// Why the page waits for a run settings draft, by the draft: the rules', else the folder's.
    pub(crate) fn settings_draft_waits(&self) -> Option<&'static str> {
        if self.settings_unsaved() {
            Some("Save or discard the changes in Campaign, Rules and runs first.")
        } else if self.edited_folder().is_some() {
            Some("Save or discard the folder changes in Campaign, Link and folder first.")
        } else {
            None
        }
    }
    /// The open run's name, if it has changes that are not on disk.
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
    /// The open draft's difficulty. Worked out again only when the draft, an edit or the
    /// campaign's read changes.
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
    /// How often frames asked for the open draft's difficulty, and how often it was worked out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn difficulty_counts(&self) -> (usize, usize) {
        self.difficulty_counts
    }
    /// The Encounters page has an encounter or group open, including a clean draft.
    pub fn builder_open(&self) -> bool {
        self.draft.is_some() || self.group_draft.is_some()
    }
    /// The encounter editor is what the Encounters page shows.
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

    /// The saved runs as they stand, with their index, for the Session plan and the Timeline:
    /// each holds it until the saved runs change, and looks runs up in it (issue #1041).
    pub fn saved_runs(&self) -> splat_session_records::saved_runs::SavedRuns {
        self.runs_now().as_they_stand()
    }

    pub fn saved_party(&self, run: Uuid) -> Option<&BTreeMap<Uuid, (i64, i64)>> {
        self.snapshot.as_ref()?.runs.party(run)
    }

    /// Every encounter the campaign has, for a session's plan.
    /// Row 123: which read of the campaign's encounters and groups this is. It changes when
    /// they are read again or a saved encounter changes them, so a copy of their names is made
    /// once for each.
    pub fn plan_revision(&self) -> Option<Uuid> {
        self.snapshot.as_ref().map(|snapshot| snapshot.revision)
    }
    /// The revision of the fights `plan_fights` lists: it changes with each new read of the
    /// encounters and each save of one, never on a quiet frame.
    pub fn plan_fights_revision(&mut self) -> crate::design::memo::Revision {
        self.plan_fights_read
            .set(self.snapshot.as_ref().map(|snapshot| snapshot.revision));
        self.plan_fights_read.revision()
    }

    /// The Session plan's fights and groups (`plan_fights`, `plan_groups`), listed again only when
    /// the snapshot changed (`plan_fights_revision`; both come from it) or the saved runs did (a
    /// fight lists its unfinished run: `saved_runs_revision`), never on a quiet frame.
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
        let mut fights: Vec<PlanFight> = self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .templates
                .iter()
                .map(|template| PlanFight {
                    saved: runs.unfinished_of(template.id).cloned(),
                    unsourced: None,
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
                // Each file of an encounter whose id two files claim: the plan resolves a line
                // that names them to both, and names the files (no row vanishes).
                .chain(snapshot.catalogue.claimed(&["encounter"]).map(|duplicate| {
                    PlanFight::unprepared(
                        duplicate.entry.id,
                        duplicate.entry.name.clone(),
                        duplicate.entry.path.clone(),
                    )
                }))
                .collect()
        });
        splat_session_records::encounters::resolve_unsourced(&mut fights, &runs);
        fights
    }
    /// The folder that holds this campaign's saved runs (`Snapshot::runs_directory`).
    pub fn run_directory(&self, active: &Campaign) -> Option<std::path::PathBuf> {
        self.snapshot.as_ref()?.runs_directory(active).ok()
    }
    /// Why no fight can start now, in words.
    pub fn plan_blocked(&self) -> Option<&'static str> {
        self.start_blocked().or(self
            .reading
            .busy()
            .then_some("Still reading this campaign."))
    }
    /// The words of the last act that did not start or open a fight, taken: a DM screen tile
    /// that asked says them in its own footer, in place of this page.
    pub fn take_refusal(&mut self) -> Option<String> {
        self.error.take().map(EditorMessage::into_text)
    }
    /// Whether `row` is the open run's own fight: its file and its id, as the saved runs tell
    /// two fights apart (`runs::covers`). A sync can put another fight at the open run's
    /// path; that one is not the open fight. The editor's `Back to fight` and its press both
    /// ask this one question.
    pub(super) fn open_run_is(&self, row: &crate::encounter_run::SavedRunInfo) -> bool {
        self.run
            .as_ref()
            .and_then(crate::encounter_run::Run::live_info)
            .is_some_and(|open| runs::covers(&open, row))
    }
    /// Reopen a saved run, to read it or go on with it.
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
            // The saved run is read first, as at Start fight; then an ended fight still open
            // closes (History keeps it). A run that does not open leaves the ended one open.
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
    /// Go on with a fight that ended: open its run, and take the ending away as one step that
    /// Undo puts back.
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
        // The app has the Timeline, so it answers this by the rule before the next frame.
        if let Some(run) = &mut self.run
            && run.ended()
        {
            run.page
                .request_unend(crate::encounter_run::Unend::Continue);
        }
        self.set_history_read(None);
        self.go_to_run = Some(if open_here {
            RunEntry::Return
        } else {
            RunEntry::Open
        });
        self.error = None;
    }
    /// Work out again, by `continue_blocked`, whether the ended fights on screen can go on: the
    /// open run, and the fight read in History. The rule reads every event, so only when the
    /// Timeline or those fights changed.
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
        // An edit that waits for its save over a file that changed on disk: the rule cannot say
        // which fight was played last, as `Run::unend` finds (review of PR 666).
        let unsettled = timeline.unsaved() && timeline.moved_under_edit.is_some();
        let key = (timeline.changes(), ended, read, unsettled);
        if self.continue_key == Some(key) {
            // A restored or deleted encounter changes no key: the answer checks it each frame.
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
    /// The DM screen can offer the newest unfinished fight when none is open.
    pub fn paused_run(&self) -> Option<&crate::encounter_run::SavedRunInfo> {
        if self.has_run() {
            return None;
        }
        self.runs_now().paused()
    }
    /// How many runs as they stand are unfinished, counted when the runs were read.
    pub fn paused_run_count(&self) -> usize {
        self.runs_now().unfinished_count()
    }
    /// A new encounter from a session's plan. It joins the plan, and back leads there.
    /// Whether a fight is open that has not ended.
    pub fn run_takes_arrivals(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(crate::encounter_run::Run::takes_arrivals)
    }
    /// The open run's panel for what joins the fight.
    pub fn show_arrivals(&mut self, group: Uuid) {
        if let Some(run) = &mut self.run {
            run.show_arrivals();
            run.arrival_offer.requested = Some(group);
        }
    }
    /// Save cannot accept a roll or add an effect for the DM.
    fn held_reason(&self, draft: design::Unsaved) -> (&'static str, &'static str) {
        if let Some(choice) = self.staged_choice()
            && !self.encounter_dirty()
        {
            (choice.reason(), choice.reason())
        } else {
            (draft.reason(), draft.short_reason())
        }
    }

    /// B4, E1: an unsaved draft (encounter, group or creature) holds the open drafts: a plan or
    /// run route that would replace one is refused with that draft's reason, and every draft is
    /// kept. The reason when refused.
    fn replacement_held(&mut self) -> Option<&'static str> {
        let reason = self.held_reason(design::first_unsaved(self)?).0;
        self.fail(reason.to_owned());
        Some(reason)
    }
    /// Assemble a group where the plan is, with the session's note still beside it. Refused,
    /// with every draft kept, while one is unsaved.
    pub fn new_group_in_plan(&mut self) -> PlanOpen {
        if let Some(reason) = self.replacement_held() {
            return PlanOpen::Refused(reason);
        }
        self.begin_group("");
        self.group_in_plan = true;
        PlanOpen::Opened
    }

    /// Keep other drafts safe when a search leads out of the fight.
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
    /// Open a group in the plan. `Failed` when it cannot be read (Encounters says why);
    /// `Refused` while a draft is unsaved, with that draft's reason, every draft kept. The caller
    /// gives the group its host only on `Opened`.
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
    /// A new group started in the plan was discarded there, and can come back.
    pub fn group_discarded_in_plan(&self) -> bool {
        // The plan shows it again, so an encounter draft left open cannot hide it there.
        self.group_in_plan && self.group_draft.is_none() && self.discarded_group.is_some()
    }
    /// The discard the plan shows, as the line of this page's kept store: the store's own
    /// words, Undo and ticket, so the Session plan's footer orders it by the order the store
    /// issued at the discard and its press reaches only that entry
    /// (`undo_group_discard_in_plan`). Its id is `()`: the plan maps it to its own press.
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
    /// The plan footer's `Undo discard` of the line `group_discard_line` made, by its ticket: a
    /// discard replaced or ended since is gone, and nothing changes.
    pub fn undo_group_discard_in_plan(&mut self, ticket: design::results::Ticket) {
        let mut kept = std::mem::take(&mut self.kept);
        let _ = kept.undo_by(ticket, |mark| {
            if mark.0.kind == KeptResult::GroupDiscarded && self.group_discarded_in_plan() {
                self.group_draft = self.discarded_group.take();
                self.message = None;
                self.error = None;
                Ok(())
            } else {
                Err(())
            }
        });
        self.kept = kept;
    }
    /// The groups a session's plan can offer and link: those for any encounter. A group that
    /// belongs to one encounter comes with that encounter.
    pub fn plan_groups(&self) -> Vec<Arc<crate::encounter_run::RunGroup>> {
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            // Resolved by id before any filter (`groups::plan_offer`): a group whose id two
            // files claim gives every file, so the plan names them and opens none.
            snapshot.plan_groups.clone()
        })
    }
    /// B4c: whether the plan's refusal for `group` still stands: a draft is unsaved and the
    /// campaign still has the group. Read only while a refusal is stored; the drafts are
    /// compared again only when the campaign was read again.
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
    /// Test only: whether the campaign read offers a creature of this name to the encounter
    /// search (the creatures the campaign's package choices use).
    #[cfg(any(test, feature = "test-support"))]
    pub fn searchable_creature(&self, name: &str) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.creatures.iter().any(|c| c.name == name))
    }
    /// No plan refusal is stored: its check is forgotten, so a new one compares afresh.
    pub fn forget_plan_refusal(&mut self) {
        self.plan_refusal_check = None;
    }
    /// The stable id of the plan's group at `path`, if the campaign has it.
    pub fn plan_group_id(&self, path: &str) -> Option<Uuid> {
        self.snapshot
            .as_ref()?
            .groups
            .iter()
            .find(|group| group.path == path)
            .map(|group| group.id)
    }
    /// Why a group cannot be assembled from the plan now.
    /// The unsaved draft that refuses it says which it is, from the back lines' recipe (R38):
    /// the encounter, its group or a creature, each with its own reason.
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
    /// A new fight from the plan. Refused, with every draft kept, while one is unsaved.
    pub fn new_from_plan(&mut self, session: Option<Uuid>) -> PlanOpen {
        if let Some(reason) = self.replacement_held() {
            return PlanOpen::Refused(reason);
        }
        self.new_encounter();
        self.from_session = session;
        self.plan_on_save = true;
        PlanOpen::Opened
    }
    /// Start a fresh encounter draft from the list or the session plan.
    pub fn new_encounter(&mut self) {
        self.clear_notice();
        self.search.clear();
        let mut draft = Draft::new();
        // Nearly every fight has the party in it, so nearly every draft starts that way.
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

    /// A planned fight's `Edit encounter` (W1-D1): that encounter, found by its ID, opens in the
    /// editor read from its file at the click, and the editor's way back is the session. The plan
    /// blocks the act while the editor holds unsaved words; a group left open with nothing
    /// unsaved gives way, so the page shows this encounter. When the encounter is gone, or its
    /// file is gone or now holds another encounter, nothing opens and the words say why, for the
    /// plan. `session` is where the editor's way back leads.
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
        // A file moved or deleted since the campaign was last read.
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

    /// The saved encounter open in the editor, for the window's Back and Forward (`places`). A
    /// new encounter that was never saved is no place to return to.
    pub fn open_encounter(&self) -> Option<Uuid> {
        self.draft
            .as_ref()
            .filter(|draft| draft.baseline.is_some())
            .map(|draft| draft.id)
    }

    /// Current title of a saved encounter for the window history.
    pub fn encounter_name(&self, id: Uuid) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.templates.first_with_id(id)?.name)
    }

    pub fn encounter_source(&self, id: Uuid) -> Option<&str> {
        let row = self.snapshot.as_ref()?.templates.first_with_id(id)?;
        Some(design::layout::picker_folder(&row.path, &row.name).unwrap_or(&row.path))
    }

    /// Whether the campaign still has the encounter `id`, by the templates' id index. While
    /// the campaign is read nothing is known to be gone.
    pub fn has_encounter(&self, id: Uuid) -> bool {
        self.snapshot
            .as_ref()
            .is_none_or(|snapshot| snapshot.templates.first_with_id(id).is_some())
    }

    /// Whether the campaign's encounters are read: the page is settled.
    pub fn is_read(&self) -> bool {
        self.snapshot.is_some()
    }

    /// The window's Back or Forward to this page: the encounter `id` opens in the editor, or,
    /// with `None`, the editor closes to the list. While a draft is unsaved nothing changes and
    /// the page says why, as for a fight from the plan; every draft is kept. True when the page
    /// shows the place.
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

    /// The DM left the editor by another way than its own way back (the rail, another page):
    /// `Back to session` would no longer lead to the session the DM came from.
    pub fn end_session_route(&mut self) {
        self.from_session = None;
    }

    /// The file the editor holds, for the visual tests.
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
    /// `Start fight` in a reader or in a scene's menu: what the editor's `Start fight` does for a
    /// new encounter, in one act. It saves `Fight with <name>` with the party and the creature,
    /// then starts its run, which saves at once. When an encounter of that name, or of that name
    /// with a number, was never run and holds what this would save, that one starts, so a wrong
    /// click leaves no second encounter. An NPC with no stat block opens the run's form for a
    /// creature made up at the table, with its name filled in.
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
        // The campaign as it is at the click: a party sheet or an encounter written a moment
        // ago, before the next content poll, is part of what the fight saves or reuses.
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
        // What a click saves: every slot as written, apart from its key and the form of its
        // creature's reference, and the rest of the setup.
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
        // The names taken, and each one's runs, looked up: one pass of the templates for the
        // press, none of the runs (issue #1041).
        let mut taken = std::collections::HashMap::new();
        for template in &snapshot.templates {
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
            let run = runs.any_of(template.id, &template.name);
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
            // This draft is not the open one, so no refusal watch follows it: its words fail.
            let act = match draft.save_with(active, modules, self.snapshot.as_ref()) {
                Ok(act) => act,
                Err(error) => {
                    self.fail(error.into_text());
                    return;
                }
            };
            self.draft = Some(draft);
            self.open_run(active, modules);
            self.draft = None;
            self.reload_snapshot(active, modules);
            self.saved = true;
            self.write_warning = act.warning().map(str::to_owned);
        }
        if fight.creature.is_none()
            && let Some(run) = self.run.as_mut()
        {
            run.made_up(&fight.name);
        }
    }
    /// A Library press belongs to this exact encounter or group, even when the
    /// DM changes the target group without changing the encounter.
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

    /// Return the actual editor result, so either page can undo the addition.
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
    /// What the rail calls the open draft.
    pub fn draft_word(&self) -> &'static str {
        if self.group_draft.is_some() {
            GROUP_DRAFT
        } else {
            ENCOUNTER_DRAFT
        }
    }
    /// What a message calls the open draft.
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
    /// The encounter itself has unsaved changes, apart from any creature open beside it.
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
    /// Read the campaign anew: the page empties, and the read starts at the next poll, from the
    /// inputs then (`reading`).
    fn reload(&mut self, campaign: Campaign) {
        // A reload is a disk event too: a separated copy changed by another program ends.
        self.refresh_file_results();
        self.creature = None;
        self.set_history_read(None);

        // A discarded draft belongs to its campaign. Undo must not save it into another.
        if self.active.as_ref().is_none_or(|old| old.id != campaign.id) {
            self.recent_creatures.clear();
            self.write_warning = None;
            self.discarded = None;
            self.discarded_group = None;
            self.discarded_rules = None;
            self.made_rule = None;
            self.rules_saved = None;
            self.settings = settings_drafts::SettingsDrafts::default();
        }
        // Its path can be out of date after this, so undo could put it where nothing lists it.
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
    /// G118: the Ready rows' kept lines end with the snapshot they were fitted for: at a
    /// reload or a campaign switch, and when a load fails.
    fn forget_ready_lines(&mut self) {
        self.ready_lines = crate::difficulty::Kept::default();
        self.ready_lines_seen = None;
    }
    /// Ask for a read of the campaign that keeps the open draft and edited settings. It starts
    /// at the next poll, from the inputs then, and ends any read in flight (`reading`).
    fn want_refresh(&mut self) {
        self.reading
            .step(reading::Event::Want(reading::Kind::Refresh));
    }
    /// New content on disk. The open draft stays, however unsaved (T8.1).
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
            // A disk change: a separated copy changed by another program ends its result.
            self.refresh_file_results();
            self.want_refresh();
        }
    }
    /// Keep the snapshot current. The shell calls this every frame.
    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll_reads(ctx, campaigns);
        self.note_run_facts();
    }

    /// The revision of the saved-run facts (`RunFacts`): it changes when the run list is read
    /// again (a deleted or restored run, a reload) or the open run starts, ends or leaves Setup,
    /// as of this frame's `poll`. A kept result whose words name the fights that keep their
    /// saved HP keys its words by it (`sessions::page::Plan::saved_runs_revision`, the Timeline's
    /// `set_saved_runs`).
    pub fn saved_runs_revision(&self) -> crate::design::memo::Revision {
        self.run_facts.0.revision()
    }

    /// Note the saved-run facts: a revision and the open run's id and running flag, constant
    /// work with no string copied (`Run::keeps_saved_hp`), never the run list.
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
        self.run_facts.0.set(facts);
    }

    /// The one install of the window's open run: from now on it holds its file
    /// (`Run::hold_file`), so its own saves are no news to the list.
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
        // A run restored at startup comes before the first load. With nothing loaded,
        // there is nothing a load could drop, so it does not wait for the run to close.
        if !held
            && let Some(active) = campaigns.active_campaign()
            && match &self.active {
                None => true,
                Some(c) => (c.id != active.id || c.path != active.path) && !self.dirty(),
            }
        {
            self.reload(active);
        }
        // The page's campaign as the app has it now (a D&D Beyond link made since): every read
        // begins from it, and a read that began from another lands nowhere.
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
        // A held page still asks: the read starts and waits, as a test that holds reads expects
        // after a save. The run list is read on this thread, so it waits for the hold's end.
        if let Some(inputs) = inputs {
            self.follow_reads(inputs);
        }
        if !held {
            self.follow_run_folder();
        }
        // Only a dropped key can leave a dead result. Ending a result can drop the last copy of
        // another draft (a removed group's Undo holds that group), so it looks again.
        while self.dead_keys_seen != results_key::dead_keys() {
            self.dead_keys_seen = results_key::dead_keys();
            self.end_dead_results();
        }
    }
    /// The member and editor results whose draft no longer exists end. A result watches its
    /// draft's key (`results_key`), which every copy of the draft shares: the open draft, a
    /// discard that Undo discard restores, a group a removed group's Undo holds. A draft that is
    /// dropped (closed, discarded for good, read again, another campaign's) drops its key with
    /// it, so nothing marks that end. It runs only after a key was dropped, and costs the
    /// number of stored results. The editor results go first: a removed group's Undo holds that group's key.
    fn end_dead_results(&mut self) {
        self.editor_results
            .end_unreachable(|mark| mark.draft.alive());
        self.member_results
            .end_unreachable(|mark| mark.draft.alive());
    }
    fn save_draft(&mut self, _ctx: &StateContext, active: &Campaign, modules: &[Module]) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let path = draft.path.clone();
        self.watch_refusals(path);
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if let Some(error) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| draft.validate(snapshot).err())
        {
            self.refused(error);
            return;
        }
        let outcome = draft.save_with(active, modules, self.snapshot.as_ref());
        draft.groups_written = false;
        match outcome {
            Ok(act) => {
                self.saved = true;
                self.error = None;
                self.write_warning = act.warning().map(str::to_owned);
                self.message = Some("Encounter saved.".into());
                Self::record_kept(&mut self.kept, self.active.as_ref(), KeptResult::Saved);
                // AB1, FB1: the open fight from this encounter keeps its own copy of the Prep
                // text. The same Save gives it the new words; its combat state stays.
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
                    // A saved encounter can have a new name: what is read from the list is new.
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
                self.take_refused_read(*read);
                let invalid = self.draft_refusal(refusal);
                self.refused(invalid);
            }
            Err(ActFault::Failed(words)) => self.act_failed(words),
        }
    }
    /// Open the creature on this row beside the roster, with `focus` taking the keyboard: the
    /// campaign's own opens as it is; any other opens as a draft of a campaign copy, which its
    /// Save writes and puts in this row (nothing is written before). A refused open changes no
    /// form, no focus and no text: it says why.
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
            // The first name that no entry has and whose file is free.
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
                    encounter: Some(draft.id),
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

    /// `form` opens beside the roster, in Add participants' place. It is another form, so the
    /// last one's `Undo discard` ends.
    fn open_creature_form(&mut self, form: CreatureEditor) {
        self.creature = Some(form);
        self.discarded_creature = None;
        self.editor_pane = EditorPane::Add;
    }

    /// What every new read does before it becomes the list (`land`, `reload_snapshot`): a
    /// refresh keeps the old read's creature names, and the run settings drafts drop the edits
    /// the file now holds. The saved settings and the manifest's text are the new read's.
    fn take_read(&mut self, snapshot: &mut Snapshot, keep_names: bool, campaign: &Campaign) {
        if let Some(old) = &mut self.snapshot
            && old.campaign == campaign.id
            && old
                .basis
                .as_ref()
                .is_none_or(|basis| basis.campaign.path == campaign.path)
            && old.runs_directory(campaign) == snapshot.runs_directory(campaign)
        {
            // Content reads do not own the latest fight list. Keep the live generation,
            // including a Pause, repair or Undo that landed while this read was in flight.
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
    /// The one way a background read's result becomes the list: only a read `reading` checked
    /// (its campaign is the page's, and no change Splat made landed after it began) gets here.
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
                // A run saved after the read listed the folder (the read's other folders had no
                // change): the runs are read again before any frame draws the list.
                self.follow_run_folder();
            }
            Err(e) => {
                // The list stays as it was, and its basis is the one this read tried: the page
                // reads again at the next change, not on each frame.
                if let Some(snapshot) = &mut self.snapshot {
                    snapshot.basis = Some(basis);
                }
                self.forget_ready_lines();
                self.fail(e);
            }
        }
    }
    /// The idle page follows the basis of its list (`reading::Basis`): when the inputs changed
    /// (a package registered or removed, a D&D Beyond link made) or a change that concerns the
    /// list landed since its read (a save of an encounter, a group, a creature or a sheet, by
    /// any writer on any thread), it asks for a read. So no writer asks after its own save. A
    /// quiet frame compares the campaign, the package list and the counts.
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
    /// The runs follow the run folder: when a change Splat made there landed after the runs
    /// were read (a run closed or let its file go, a save deleted or put back, a recovery
    /// copy), they are read again now. A quiet frame compares two counts.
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
    /// Read the campaign again now: a row must not show a new creature as unavailable.
    fn reload_snapshot(&mut self, active: &Campaign, modules: &[Module]) {
        // A read made now is newer than any read still in flight or asked for: that one's
        // result is older and must not replace this one when it lands.
        self.reading.step(reading::Event::ReadNow);
        match FreshRead::make(active, modules) {
            Ok(read) => self.install_read(read, false),
            Err(e) => {
                self.forget_ready_lines();
                self.fail(e);
            }
        }
    }
    /// Save or Start refused from the read it made at the press, newer than the list. The page
    /// takes that read, with no second one, and keeps the creature names it knew, as a refresh
    /// does. So the rows, the footer and the refusal watch check the same files and name a
    /// deleted creature alike.
    fn take_refused_read(&mut self, read: FreshRead) {
        // Newer than any read in flight or asked for (`reload_snapshot`).
        self.reading.step(reading::Event::ReadNow);
        self.install_read(read, true);
    }
    /// The open draft's refusal after `take_refused_read`: its check of the page's read, the one
    /// the watch makes. `invalid`, the act's own, stands only when that check finds nothing.
    fn draft_refusal(&self, invalid: Invalid) -> Invalid {
        self.snapshot
            .as_ref()
            .zip(self.draft.as_ref())
            .and_then(|(snapshot, draft)| draft.validate(snapshot).err())
            .unwrap_or(invalid)
    }
    /// A read made on this frame's thread becomes the list. `keep_names` keeps the creature
    /// names of the read it replaces (`take_read`).
    fn install_read(&mut self, read: FreshRead, keep_names: bool) {
        let FreshRead {
            mut snapshot,
            basis,
        } = read;
        // The saved settings and the manifest's text are this read's; the DM's drafts stay
        // where they live (`take_read`).
        self.take_read(&mut snapshot, keep_names, &basis.campaign);
        snapshot.basis = Some(basis);
        // Every new snapshot, however it was read, says the same about the run folder.
        self.note_run_folder(&mut snapshot);
        self.snapshot = Some(snapshot);
        self.end_reused_removals();
        self.note_run_facts();
    }
    /// The DM did what the message asked, so it goes.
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
        // Resolve immediately before writing. Keep the draft borrowed until the copy
        // is in place, so a missing row can never redirect a file to another creature.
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
                let warning = made.warning().map(str::to_owned);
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
                self.refresh_after_write(active, modules, warning);
                // A creature made up beside the roster joins it at its first Save, with a
                // result whose Undo takes it back.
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

    /// `New creature` in Add participants: a creature the DM makes up opens beside the roster,
    /// in Add participants' place; its first Save writes it and adds it to the roster.
    pub fn new_creature(&mut self) {
        if self.creature_dirty() {
            self.fail(BLOCKED_BY_CREATURE.to_owned());
            return;
        }
        self.clear_notice();
        self.open_creature_form(CreatureEditor::made_up());
    }
    /// A completed note action ends its previous error. Keep a failure of the new read
    /// separate from any warning about the write.
    fn refresh_after_write(
        &mut self,
        active: &Campaign,
        modules: &[Module],
        warning: Option<String>,
    ) {
        self.error = None;
        self.reload_snapshot(active, modules);
        self.saved = true;
        self.write_warning = warning;
    }
    /// What the roster and the creature beside it asked for, once neither pane is borrowed.
    fn after_panes(&mut self, step: Option<CreatureStep>) {
        match step {
            Some(CreatureStep::Close) => {
                self.clear_notice();
                // A form closed with changes (`Discard creature changes`) is kept whole, for
                // `Undo discard`: a made-up creature or a copy before its first Save has
                // nowhere else to come back from.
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
    /// The fight from the saved encounter: `Refused` when its check against a read made now
    /// finds a fault.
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
        // The participants the rows before this one make (`encounter_run::keyed`).
        let mut placed = 0usize;
        // Remember which rows follow the session before a slot's explicit
        // starting HP becomes indistinguishable from the sheet's own value.
        let mut automatic_hp = Vec::new();
        for (index, slot) in fresh.setup.roster.iter().enumerate() {
            let row = || roster_row(index, slot, &snapshot);
            let reference = slot.creature.as_ref().ok_or(PARTY_FROM_CAMPAIGN)?;
            let id = snapshot.catalogue.resolve_ref(reference)?;
            // A synced player's sheet decides these, so the run starts from its copy of the sheet.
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
            fresh.name,
            participants,
            format!(
                "{}\n\n{}\n\nPhases, assumptions, completion conditions, and limits are resolved manually.\n\n```yaml\n{setup}\n```",
                splat::content::list_formats::prose(&entry),
                crate::encounter_run::SETUP_HEADING,
            ),
        )?;
        run.set_sides(Sides::from_encounter(&fresh.setup.sides));
        run.came_from(entry.id);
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
    ) {
        if let Some(run) = &mut self.run {
            run.tick_sync(
                ctx,
                login,
                active.and_then(|c| c.dndbeyond_campaign_id.as_deref()),
            );
            run.autosave();
        }
    }
    /// The run file owns its sync choice. An old window cannot turn it back on.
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
    /// What the run reads from this page before the Run page draws: the
    /// campaign's creature names, groups, scale and creatures, and tonight's planned groups.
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
    /// The DM closed the run on the Run page: it goes, and the list reads its
    /// runs again.
    pub fn close_shown_run(&mut self, active: &Campaign, pending_forms: bool) {
        let Some(run) = self.run.take() else {
            return;
        };
        // A setup nobody touched holds nothing. It would only be a line to remove later.
        let fault = run.remove_untouched_setup(pending_forms);
        // Release the live file before the list notes its change count.
        let closed = run.path().map(std::path::Path::to_owned);
        drop(run);
        self.read_run_list(active, closed.as_deref());
        if let Some(error) = fault {
            self.fail(error);
        }
    }
    /// AB1: a folder that held this campaign's runs and is now gone is a read failure, not an
    /// empty list, also after a reload. The page remembers that the folder held runs until the
    /// campaign changes.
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
    /// The synchronous refresh that Make it yours, a creature save and a group removal run,
    /// for the scenarios.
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
        // Noted before the list is read, so a run saved while it reads is counted.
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
        // The new list is read now, between polls: its revision is published now too, so what
        // keeps a copy by it (the Session plan's saved runs) never draws the old list.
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

    /// `Discard changes` in the encounter editor: the saved encounter comes back, and the draft
    /// waits for one step of undo.
    fn discard_draft(&mut self, active: &Campaign) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        self.clear_notice();
        self.creature = None;
        self.plan_on_save = false;
        // A new draft has nothing to go back to, so it is no longer the session's.
        if draft.baseline.is_none() {
            self.from_session = None;
        }
        if draft.baseline.is_some() {
            match Draft::open(&active.path, &draft.path) {
                Ok(d) => self.draft = Some(d),
                Err(e) => self.fail(e),
            }
        }
        // Its refusal was the discarded draft's: the words go with it. The watch stays for its
        // path, so the saved encounter (or the draft that Undo brings back) is checked again.
        if matches!(self.error, Some(EditorMessage::Refused(_))) {
            self.error = None;
        }
        self.validated = None;
        self.discarded = Some(draft);
        self.discarded_group = None;
        self.stamp_kept(KeptResult::Discarded);
        true
    }
    /// The undo of `discard_draft`.
    fn undo_discard(&mut self) {
        self.draft = self.discarded.take();
        self.message = None;
        self.error = None;
    }
    /// A discard's result ends when the draft of its kind has changes again: a creature's
    /// changes and a group's are not this encounter's, and leave its undo alone.
    fn expire_discards(&mut self) {
        if self.draft.as_ref().is_some_and(Draft::dirty) {
            self.discarded = None;
        }
        if self.group_draft.as_ref().is_some_and(GroupDraft::dirty) {
            self.discarded_group = None;
        }
    }

    /// A kept result of `kind` was just made: it is now the newest.
    fn stamp_kept(&mut self, kind: KeptResult) {
        Self::record_kept(&mut self.kept, self.active.as_ref(), kind);
    }

    /// `stamp_kept` on the store alone, for an action that holds another part of the page.
    fn record_kept(
        kept: &mut design::Results<KeptOwner, KeptMark>,
        active: Option<&Campaign>,
        kind: KeptResult,
    ) {
        if let Some(root) = active.map(|active| active.path.clone()) {
            kept.record(KeptMark(KeptOwner { root, kind }));
        }
    }

    /// The kept results that show now, newest first, each with its owner in the page's store.
    /// `page` is the Encounters list, which shows every kind; an editor shows only the discard
    /// of its own kind. A result whose data was dropped (a new draft, a save, another removal)
    /// leaves the store here: its owner changed.
    fn kept_results(&mut self, page: bool) -> Vec<KeptResult> {
        self.expire_discards();
        // Every kind with whether its data is still held, and whether this view shows it.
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
            // Only Rules and runs shows it (`run_settings`).
            (
                KeptResult::RulesDiscarded,
                self.discarded_rules.is_some(),
                false,
            ),
            // Only the folder's own block shows its result.
            folder(CombatFolder::Runs),
            folder(CombatFolder::Encounters),
            folder(CombatFolder::Groups),
            (KeptResult::HouseRuleMade, self.made_rule.is_some(), false),
        ];
        let Some(root) = self.active.as_ref().map(|active| active.path.clone()) else {
            return Vec::new();
        };
        // A result ends when its data went. That can only change with the store or the data
        // held, so a frame where neither changed ends nothing.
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
        // Removals are in their own store (`removals`), which only the list walks.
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

    /// A kept result as a typed footer line, from the data its kind holds: a discard is a
    /// notice with its Undo, a removal and a deleted run are results, a deleted run with changes
    /// that never reached D&D Beyond is a warning that keeps its Undo, a save has no Undo.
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
            // V6: a finished change has the success tone. Its name tells two removals' Undos
            // apart.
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

    /// Each kept result of `kinds` in the page's store, as a footer line for this frame.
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

    /// The list's footer lines, for both views: the kept results with their tickets, then why
    /// the last act failed, then an unreadable run folder with `Edit run folder`.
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

    /// The Undo of the kept result a footer press names by its ticket. A result that was
    /// replaced or ended since is `Gone`: nothing happens. A failed Undo keeps its result, with
    /// its order, and says why.
    fn undo_by_ticket(
        &mut self,
        ticket: design::results::Ticket,
        campaign: Option<(&Campaign, &[Module])>,
    ) {
        let Some((active, _)) = campaign else { return };
        let mut kept = std::mem::take(&mut self.kept);
        let _ = kept.undo_in(&active.path, ticket, |mark| {
            if self.undo_kept(mark.0.kind, campaign) {
                Ok(())
            } else {
                Err(())
            }
        });
        self.kept = kept;
    }

    /// The Undo of a removal its line names by its ticket (`removals`).
    fn undo_removal(
        &mut self,
        ticket: design::results::Ticket,
        campaign: Option<(&Campaign, &[Module])>,
    ) {
        let Some((active, _)) = campaign else { return };
        let mut removals = std::mem::take(&mut self.removals);
        let _ = removals.undo_in(&active.path, ticket, |mark| {
            if self.undo_kept(mark.0.kind, campaign) {
                Ok(())
            } else {
                Err(())
            }
        });
        self.removals = removals;
        // The Undo reads the campaign again, which can end other removals.
        self.end_gone_removals();
    }

    /// End each removal whose note is in the campaign again: a note with its id (a sync put
    /// it back, or at another path), or a file at its path. Its Undo would put a second note
    /// with that id, or old words over newer ones. Runs when a read of the notes lands.
    fn end_reused_removals(&mut self) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        // A partial list can omit a note. A second claim on its ID is positive evidence,
        // even if the original still has exactly the words we wrote.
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

    /// End the result of each removal that `removed` no longer holds, in every campaign's
    /// scope: its Undo worked, a reload dropped it, or its note is back. Runs where `removed`
    /// changes, never on a frame.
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

    /// Move the encounter draft's new results into the store, with their data (the order is
    /// issued now, in the frame of the act), and end those whose data went: a Save, or an edit
    /// of the replaced rows. A discarded draft's results stay in the store, hidden (its
    /// `results_key` is not the clean draft's), and show again with Undo discard (review of
    /// PR 339).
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
        // A Save ends the results from before it, one per removed row too; a result made after
        // it is new.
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

    /// The encounter draft's results in the store, as footer lines for this frame.
    fn editor_result_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
    ) -> Vec<design::outcome::KeptLine<'f, FooterPress>> {
        let (Some(root), Some(draft)) = (self.active.as_ref(), self.draft.as_ref()) else {
            return Vec::new();
        };
        // Added batches and removed rows each keep their own result.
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

    /// The editor footer's lines, from the state as it is now (`editor_view` reads them after
    /// the panes' acts): the results it records now, then the reasons, then the file's flags.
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
        // N4 (lead rule): the reason that disables Save now is always painted. A stored
        // failed-action message stays as its own line while it holds, unless it only repeats
        // the cause that the owned groups' next step answers.
        let (groups_reason, groups_cause) = groups_reason.unzip();
        if let Some(error) = self.error.clone()
            && groups_cause.as_deref() != Some(error.text())
        {
            // A deleted entry and an unreadable file are stated in the rows' tone too. A refused
            // Start says first that no fight started (SE3, AE4), while the check it answers holds.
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
            // F2, R35: the owned groups' chosen reason, as its next step where a row or field
            // says the cause (an empty group, a blank name or side, a member's row), in its own
            // typed tone (R41).
            messages.outcome(FaultMessage::new(&reason));
        }
        for fault in self.draft.iter().flat_map(|draft| &draft.group_faults) {
            messages.outcome(FaultMessage::new(fault));
        }
        // The encounter file's flags last, one fault each; the last one says what to do and
        // holds the file's line with its links.
        if let Some(unread) = unread {
            for fault in unread.faults() {
                let file = fault.file.as_deref().map(|path| (root, path));
                messages.outcome(unread_message::<FooterPress>(&fault.fault, file));
            }
        }
    }

    /// A press in the encounter editor's footer: each Undo reaches only the entry its line came
    /// from, by its ticket. A result that was replaced or ended since is `Gone`: nothing happens.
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
            // The run folder's own choices (`folder_press`).
            FooterPress::ChooseFolder
            | FooterPress::EditHouseRule
            | FooterPress::ReplaceMissing(_)
            | FooterPress::MoveRuns(_)
            | FooterPress::SaveWithoutMoving(_)
            | FooterPress::KeepMine => {}
        }
    }

    /// The Undo of the draft result a footer press names by its ticket: the draft gets its
    /// roster or its removed group back, and its other edits stay.
    fn undo_editor(&mut self, ticket: design::results::Ticket) {
        let mut results = std::mem::take(&mut self.editor_results);
        let _ = results.undo_by(ticket, |mark| match self.draft.as_mut() {
            // Recheck the affected rows at the press, after any edits in this frame.
            Some(draft) if draft.results_key.id() == mark.owner.draft && mark.undo.holds(draft) => {
                draft.undo_result(&mark.undo);
                Ok(())
            }
            _ => Err(()),
        });
        self.editor_results = results;
        // An open form is keyed by place; the place may now hold another row or member.
        self.expanded = None;
    }

    /// Move each group draft's new member result into the store, with its data (its order is
    /// issued now, in the frame of the act). Each member keeps its latest action. A discarded
    /// draft's result stays in the store, hidden (its
    /// `results_key` is not the clean draft's), and shows again with Undo discard (review of
    /// PR 339).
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
                // Keep the original places of members still away, even when two removals
                // take the same visible row. Undo may bring either one back first.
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

    /// Each separation of this campaign as a footer line, newest first, with its Undo.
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

    /// The Undo of the member result a footer press names by its ticket: the group draft that
    /// owns it gets its member back. `Gone` does nothing.
    fn undo_member(&mut self, ticket: design::results::Ticket) {
        let Some(shown) = self.member_results.get_by(&ticket) else {
            return;
        };
        let mark = shown.value();
        let absent = match &mark.undo {
            groups::MemberUndo::Removed { index, .. } => {
                removed_places(&self.member_results, &mark.owner.root, mark.owner.draft)
                    .partition_point(|place| place < index)
            }
            _ => 0,
        };
        let _ = self.member_results.undo_by(ticket, |mark| {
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
        self.expanded = None;
    }

    /// A change to any file a separation or a house rule wrote ends its result.
    /// It runs when the page hears of a disk change (`refresh_content`, `reload`), never per
    /// frame: each check reads a note.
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
            self.kept.sweep_slot(
                event,
                &KeptOwner {
                    root: active.path.clone(),
                    kind: KeptResult::HouseRuleMade,
                },
                &mut self.made_rule,
                |made| &made.act,
            );
        }
        self.separations.sweep_files(event);
        self.package_choices.sweep_files(event);
    }

    /// A separation of this copy, or its Undo, worked: that copy's failure ends (another copy's
    /// stays).
    fn end_separation_failure(&mut self, root: &std::path::Path, path: &str) {
        if self
            .separation_error
            .as_ref()
            .is_some_and(|failure| failure.root == root && failure.path == path)
        {
            self.separation_error = None;
        }
    }

    /// Why the last separation, or its Undo, failed, when it was in the active campaign.
    fn separation_failure(&self) -> Option<String> {
        let root = &self.active.as_ref()?.path;
        self.separation_error
            .as_ref()
            .filter(|failure| failure.root == *root)
            .map(|failure| failure.words.clone())
    }

    /// The Undo of the separation a footer press names by its ticket. `Gone` does nothing; a
    /// failed Undo keeps the separation and says why.
    fn undo_separation(
        &mut self,
        ctx: &StateContext,
        ticket: design::results::Ticket,
        active: &Campaign,
    ) {
        match self.separations.undo_in(&active.path, ticket, |result| {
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

    /// Undo one kept result. A result that writes files back needs the campaign.
    /// Returns true when it worked; a failed Undo says why and keeps its data.
    fn undo_kept(&mut self, kind: KeptResult, campaign: Option<(&Campaign, &[Module])>) -> bool {
        match kind {
            KeptResult::Saved => false,
            KeptResult::HouseRuleMade => {
                let (Some(made), Some((active, _))) = (&self.made_rule, campaign) else {
                    return false;
                };
                match made.act.undo() {
                    Ok(warning) => {
                        self.made_rule = None;
                        self.reload(active.clone());
                        self.write_warning = warning;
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
                    Ok(warning) => {
                        self.kept_ready.remove(&id);
                        self.refresh_after_write(active, modules, warning);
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
                // The note must still be the one removed: read the campaign now, and refuse
                // when a note with its id or a file at its path is there.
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
                    Ok(warning) => {
                        self.removed.remove(&id);
                        self.error = None;
                        self.write_warning = warning;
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
        let warning = act.warning().map(str::to_owned);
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
        self.refresh_after_write(active, modules, warning);
        Ok(())
    }

    /// Duplicate the encounter or group the menu showed: a new note with a new id and a free name (`<name>
    /// copy`, `<name> copy 2`), with the same roster, loot and text, and none of its saved runs or
    /// History. It opens, and leaves a result whose Undo removes the new note.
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
            // The name and its file together, against the encounters listed now: the first
            // `<name> copy`, `<name> copy 2`, … that no encounter has and whose file can be made
            // now. A file that appears meanwhile (a sync) moves on to the next.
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
                let warning = made.made.warning().map(str::to_owned);
                let path = made.path.clone();
                let group = made.group;
                self.duplicated.insert(id, made);
                Self::record_kept(
                    &mut self.removals,
                    self.active.as_ref(),
                    KeptResult::Duplicated(id),
                );
                self.refresh_after_write(active, campaigns.modules(), warning);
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

    /// The Undo of a Duplicate: the new note goes while it holds the bytes Duplicate wrote, and
    /// its editor closes when it is open with no changes. A changed note, or an open editor
    /// with changes, stays, and the result says why.
    /// `Undo make creature`: the creature leaves the open roster and its note goes, only while
    /// the note holds the bytes its Save wrote, its form has no changes, and the open
    /// encounter's saved roster does not name it; otherwise it says why and removes nothing.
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
            Ok(warning) => {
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
                self.refresh_after_write(active, modules, warning);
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
        // The one test of whether an encounter's file may go (`list::removal_blocked`), as
        // Remove asks it: a saved run of the copy keeps it, or History loses its encounter.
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
            Ok(warning) => {
                self.duplicated.remove(&id);
                if open {
                    self.draft = None;
                    self.group_draft = None;
                }
                self.refresh_after_write(active, modules, warning);
                true
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    /// Remove a group or an encounter the list shows: a new removal with its own Undo. An
    /// earlier removal keeps its own.
    fn remove_note(
        &mut self,
        active: &Campaign,
        campaigns: &Campaigns,
        shown: &groups::Shown,
        kind: &str,
    ) {
        match groups::RemovedNote::remove(active, shown, kind) {
            Ok(removed) => {
                let unsynced = removed.act.warning().map(str::to_owned);
                // The note owns its result: a new removal of it replaces the old one.
                let id = Removal(removed.id);
                self.removed.insert(id, removed);
                Self::record_kept(
                    &mut self.removals,
                    self.active.as_ref(),
                    KeptResult::Removed(id),
                );
                self.refresh_after_write(active, campaigns.modules(), unsynced);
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
        if let Some(path) = self.draft.as_ref().map(|draft| draft.path.clone()) {
            self.watch_refusals(path);
        }
        if let Some(error) = self
            .snapshot
            .as_ref()
            .zip(self.draft.as_ref())
            .and_then(|(snapshot, draft)| draft.validate(snapshot).err())
        {
            self.start_refused(error);
            return;
        }
        // The new fight is decided first, with every refusal; then an ended fight still open
        // closes (History keeps it). A refused Start leaves the ended fight open.
        match self.start_run(active, modules) {
            Ok(run) => {
                if let Err(error) = self.close_ended_run(active) {
                    // The new fight's untouched setup goes: it would only be a line to remove.
                    let fault = run.remove_untouched_setup(false);
                    self.fail(fault.map_or_else(|| error.clone(), |f| format!("{error} {f}")));
                    return;
                }
                self.install_run(run);
                self.go_to_run = Some(RunEntry::Open);
                self.error = None;
            }
            Err(ActFault::Refused { refusal, read }) => {
                self.take_refused_read(*read);
                let invalid = self.draft_refusal(refusal);
                self.start_refused(invalid);
            }
            Err(ActFault::Failed(words)) => self.act_failed(words),
        }
    }

    /// The encounter file's flags and unread roster rows, from its source and the campaign's
    /// creature names. FC3: the roster shows each row that blocks Start fight in its place: the
    /// faults move there (kept for this draft in `ctx`); nothing is copied.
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

    /// Rules and runs' footer (the GPUI tab's): each line from its owner as the acts left it:
    /// the discard's result with its Undo, the made note's result, a conflict with the file with its choice, the rules commit's answer, the page's
    /// error, and the open draft.
    fn run_settings_footer<'f>(
        &mut self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        active: &Campaign,
    ) {
        // The discard's result is the page's store's (`KeptResult::RulesDiscarded`, Undo by
        // its ticket): it ends when its draft was dropped (an edit, a save, another
        // campaign), and shows while the form is unchanged.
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
        // The commit's answer (a failed save) after the standing reasons, so it never moves
        // the choice the DM pressed. Only a rules commit sets it, and only it ends it.
        for e in [self.settings.rules_error.as_deref(), self.error_text()]
            .into_iter()
            .flatten()
        {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                e.to_owned(),
            )));
        }
    }

    /// A destination edit changes neither the source nor the files the DM reviewed.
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
            // A missing directory leaves no files to move. The list still
            // explains if it had saves, and Save rechecks for new arrivals.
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

    /// Each folder shows its own Undo, conflict and save result. Only runs can move.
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
        // The folder commit's answer (a failed move, or a move's warning) after the standing
        // reasons, so it never moves the choice the DM pressed.
        if let Some(e) = folder.message() {
            messages.outcome(design::outcome::FaultMessage::new(&EncounterFault::Failed(
                e.to_owned(),
            )));
        }
    }
}

/// The source list and the exact verified subset the warning offers to move.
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

/// How often this thread read the runs a folder change leaves (`runs_left_now`).
#[cfg(any(test, feature = "test-support"))]
pub fn runs_left_reads() -> usize {
    RUNS_LEFT_READS.with(std::cell::Cell::get)
}

/// A draft's conflict with the file, with its choice to keep the DM's values. Discard takes
/// the file's.
fn conflict_message(words: &str) -> design::outcome::FaultMessage<FooterPress> {
    design::outcome::FaultMessage::new(&EncounterFault::FileWarning(words.to_owned())).choice(
        design::outcome::Choice::new(
            design::outcome::MessageChoice::Choice("Keep my changes"),
            FooterPress::KeepMine,
        ),
    )
}

/// Why Save waits while a draft conflicts with the file.
const CHOOSE_CONFLICT: &str = "Keep your changes below, or discard them.";

/// `Save run folder` waits for the folder warning's choices (ruling M4), as `Save session folder` does.
const CHOOSE_MOVE: &str = "Choose below to move the runs or not.";

/// The unread rule choices Campaign sends to Rules and runs with their repair link, by their kind,
/// never their words: each one's line and warning.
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

/// `Run settings draft discarded.` with `Undo discard of Run settings`.
impl Encounters {
    /// Trackers and Rules and runs show one result with the same ticket.
    fn made_rule_line<'f>(
        &mut self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, FooterPress>,
        active: &Campaign,
    ) {
        // The made note's result is the same store's (`KeptResult::HouseRuleMade`): it shows
        // until its Undo, the next made note or another campaign.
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

    /// `Made <note> and put it in play.`, with the note's file and its Undo.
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

    /// `Make a house rule note` made `made`: it is now Rules and runs' newest result.
    pub(crate) fn house_rule_made(&mut self, made: crate::encounter_settings::MadeRule) {
        self.write_warning = made.act.warning().map(str::to_owned);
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
pub use list::run_state_word;

fn roster_detail(detail: &str) -> String {
    let parts: Vec<_> = detail.split(" · ").collect();
    let mut result = Vec::new();
    // CR and XP beside it, as search shows them.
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
    /// A read made now (after a save, or `refresh_now`) ends the older read still in flight, so
    /// that read's result cannot land later and put back the campaign as it was before.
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

    /// #955: a page on `active`, with the app's registry of campaigns, whose first read landed.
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
                crate::campaigns::Campaigns::open_at(settings.path().join("settings.json"));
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
        /// Every read in flight or asked for lands, each on its own result, never a clock.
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
        /// A read of the campaign as the files are now, held: it has its result (read before the
        /// act that comes next) and does not land until `release`.
        fn hold_a_read(&mut self) {
            self.page.hold_reads = true;
            self.page.want_refresh();
            self.poll();
            assert!(self.page.busy(), "the read is in flight");
            self.page.wait_for_load();
        }
        /// The held read's frame: it lands, or is dropped and replaced once.
        fn release(&mut self) {
            self.page.hold_reads = false;
            self.poll();
        }
        /// The standing of the run `id` in the list as it stands.
        fn standing(&self, id: Uuid) -> Option<crate::encounter_run::Standing> {
            self.page
                .saved_runs()
                .iter()
                .find(|run| run.id == Some(id))
                .map(|run| run.standing)
        }
    }

    /// An encounter named `name` with one creature, saved, and a paused run of it (combat begun) whose file is
    /// let go.
    fn paused_run(active: &Campaign, name: &str) -> (std::path::PathBuf, Uuid) {
        let mut draft = Draft::new();
        draft.name = name.into();
        draft.add(
            stat_creature(&active.path, &format!("Wolf of {name}"), 20),
            false,
        );
        draft.save(active, &[]).unwrap();
        let editor = Encounters {
            active: Some(active.clone()),
            draft: Some(draft),
            ..Default::default()
        };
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
        // Settle the initial reads, then publish through the window and hold
        // that revision as the Plan and Timeline do while the next one lands.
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
        let before = (folder_work(), rows_walked());
        page.read_runs_again(&active);
        let rows = page.saved_runs();
        let after = folder_work();
        let work: [usize; 4] = std::array::from_fn(|i| after[i] - before.0[i]);
        assert_eq!(work, [1, 2001, 1, 1], "one replacement in a warm folder");
        assert_eq!(
            rows_walked() - before.1,
            6,
            "remove, observe, index and label three paths"
        );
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
        // The list of names stays the same, but one unknown is now a claimant.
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
        // Read in a new editor so an unsaved draft cannot mask a failed repair.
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

    /// #955: an older background read never lands after a newer state. Each walk-through holds a
    /// read that has its result from before the act, then lets it land.
    #[test]
    fn an_older_read_never_lands_after_a_newer_state() {
        use crate::encounter_run::{Command, Standing};
        // 1. A saved draft's name does not go back.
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
        crate::file_batch::fail_folder_sync(true);
        held.page.save_draft(&StateContext::new(), &active, &[]);
        crate::file_batch::fail_folder_sync(false);
        assert!(
            held.page
                .write_warning
                .as_deref()
                .is_some_and(|w| w.contains("did not confirm"))
                && held.page.saved_for_plan.as_ref().is_some_and(Result::is_ok)
                && held.page.saved_names().iter().any(|name| name == "Bridge")
                && !held.page.draft_dirty(),
            "an encounter warning preserves the saved snapshot and plan link"
        );

        // 2. A fight ended and closed before the first read lands is not offered to Resume.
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

        // 2b. The same after Save as a new run, when a sync ended the original on disk.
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
        // The hard order: no save of the open run succeeded before the conflict.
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

        // 2c (R2). The open run's own save is no news to a read, also when the worker lists the
        // runs after it (a listed run holds nothing): the read lands while the fight goes on.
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
        // The worker reads and lists the runs now, after the save.
        held.page.wait_for_load();
        held.page.gate_reads = false;
        held.release();
        assert!(
            !held.page.busy(),
            "the open run's own save holds no read back"
        );
        // Its file is held by the window's run alone: its next save reads no run list again.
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

        // 2d (R1). A write the list does not read drops no read: a session note saved in the
        // campaign folder while a read is in flight.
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
        // 2e (R1). The idle page follows its own watch: a creature saved by any writer is in
        // the list after the next frame's read, with no ask from the writer.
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

        // 2f (R4). The read's inputs are part of its basis: a package registered while a read is
        // in flight drops it, and a package removed while idle starts a read.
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

        // 3. Undo of a deleted paused fight puts it back on disk; an older read keeps it listed.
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
        // With no read in flight, the list follows a change Splat made in the run folder (a
        // run saved in another window, a recovery copy): the next frame reads the runs again.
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

        // 4. A read of campaign A does not land in campaign B after a switch.
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = campaign(a.path());
        // One D&D Beyond campaign links to one local campaign only.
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

        // 5. A dropped read's replacement reads with the campaign as the app has it now: its
        // D&D Beyond link was made while the read was in flight.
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

        // 6. A sheet saved on another thread while a read is in flight is in the next roster.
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

        // 7. A file that held another fight holds the open run after Replace: one fight there.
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
    fn run_copy_word_names_copies_and_not_the_original() {
        assert_eq!(
            super::run_copy_word("Copy 2 · Closed last · Round 2 · Paused").as_deref(),
            Some("Copy 2")
        );
        assert_eq!(super::run_copy_word("Round 2 · Paused"), None);
        assert_eq!(super::run_copy_word("Copying · Round 1"), None);
    }

    /// M3, F1 of the review of PR 450: the replacement picker ranks in the one creature order
    /// before it takes its five, so the exact name comes first, also after five names that hold
    /// it; with no words it keeps the list's first five.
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
        assert_eq!(listed.len(), 5, "fixture: five creatures listed");
        assert_eq!(names(""), listed);
        // M-E0 (review of M-Q0.2): the encounter search keeps its ranking for its view
        // (`add_view`, as the GPUI page builds it). An unchanged frame ranks no creature; new
        // words and a change of the roster each rank again.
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
        // The search lists it with why it cannot be added (the GPUI result shows these words
        // and no Add).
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

    /// FD3 edge content: unread rows that are not roster rows and roster rows with a long path
    /// each get the right words and tone (the GPUI footer draws them as typed lines).
    /// iter-22-B FD5: the warnings come from `unread_notes`. With a file line below them they name
    /// the row and the line, never the path; without one, the warning names the file.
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
        let scout = RosterFault {
            problem: "The change was not read.".to_owned(),
            ..row("iScout", 15)
        };
        assert_eq!(
            unread_row_message(&scout, None).words,
            scout.words(),
            "keep the spelling of the member's name"
        );
        // A flag read back from a saved copy has only its sentence: it follows the file or the
        // row, and no line is added, so each names its line once.
        let saved = |line: usize, message: &str| -> splat::content::layout::Flag {
            serde_json::from_value(serde_json::json!({"line": line, "message": message})).unwrap()
        };
        // R41 (lead ruling, s30 B11): an unread roster row's note is an error; another flag of
        // the file is a warning.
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
                // A flag that is not a roster row, beside two that are: it names its line only.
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
            // R41: each roster row's note in the error tone of Save's reason for it.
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
            // The run setup and Save's reason give each row the editor's words (iter-23 FA4).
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
            // Save's reason for all the rows ends with the one sentence that says what to do.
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

    /// The replacement result names what changed, with a count when it replaced several rows.
    #[test]
    fn iter18_b_replacement_words_name_the_rows() {
        assert_eq!(
            replacement_words("Cinder Wolf", 2, "Guard"),
            "2 Cinder Wolf rows replaced with Guard."
        );
        assert_eq!(
            replacement_words("Cinder Wolf", 1, "Guard"),
            "Cinder Wolf replaced with Guard."
        );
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
            for raw in [
                &slot.key,
                slot.party_slot.as_ref().unwrap(),
                &slot.creature.as_ref().unwrap().label(),
            ] {
                assert!(!label.contains(raw));
            }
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
        // G125: the rows say their entry was deleted; the message says only the next act, and
        // names and counts every such row, among rows whose creature is there.
        let mut mixed = Draft::new();
        mixed.add(id, false);
        mixed.add(guard, false);
        mixed.add(goblin, false);
        mixed.add(id, false);
        assert_eq!(
            mixed.validate(&snapshot).unwrap_err().text,
            "Choose replacements for the 2 Cinder Wolf rows and the Goblin row before you save or start a fight."
        );
        // A row with a changed name is named as the roster shows it, also beside a plain row of
        // the same creature.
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

        // The editor's frame (`editor_frame`, as the GPUI page draws it) checks the refused
        // draft again: after an edit, Discard and Undo, the reason follows the draft.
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
        // An edit: the second row comes back, and the reason counts both.
        let row = encounters.draft.as_ref().unwrap().setup.roster[0].clone();
        encounters.draft.as_mut().unwrap().setup.roster.push(row);
        let _ = encounters.editor_frame(&active);
        assert!(shows(&encounters, two), "refusal-check-edit");
        // Discard: a new draft has no saved encounter to go back to, so its refusal goes with it
        // (the page shows the list, so no editor frame runs).
        encounters.discard_draft(&active);
        assert!(
            encounters.draft.is_none() && encounters.error.is_none(),
            "refusal-check-discard"
        );
        // Undo: the draft comes back and its reason with it.
        encounters.undo_discard();
        let _ = encounters.editor_frame(&active);
        assert!(shows(&encounters, two), "refusal-check-undo");
        // A check that passes clears the stored refusal.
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

    /// Older notes do not change, and a note says so only when the DM turned this on.
    #[test]
    fn repeatable_is_written_only_when_it_is_on() {
        let mut setup = Setup::default();
        let written = serde_yaml_ng::to_string(&setup).unwrap();
        assert!(!written.contains("repeatable"));
        setup.repeatable = true;
        let written = serde_yaml_ng::to_string(&setup).unwrap();
        let read: Setup = serde_yaml_ng::from_str(&written).unwrap();
        assert!(read.repeatable);
    }
    /// Typing in a new group must not cost the DM the undo of an encounter they discarded.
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

    /// Reload is how the DM takes a change made outside Splat. Keeping the old value would
    /// write it back over that change at the next save. The run settings drafts (issue #1130)
    /// are the fields the DM edited over the file's values, in one place through every read: a
    /// commit of one draft keeps the other and its answer, and a field the DM did not edit is
    /// the file's.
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
        // No draft: the file decides, on the synchronous refresh too.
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

        // Issue #519: a folder saved with outer spaces keeps its `Saved`. Save writes it
        // trimmed, and the save row's record is the folder as the file holds it, so the
        // reload that follows (which reads it back) does not end it.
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
        // Outside Splat, a house rule note goes in play before that read lands.
        let made = crate::encounter_settings::make_house_rule_note(&active).unwrap();
        encounters.refresh_now(&active, &[]);
        assert_eq!(encounters.folder(CombatFolder::Runs), Some("Runs"));
        assert_eq!(
            encounters.run_form().map(|form| form.roster_ties),
            Some(!saved_rules.initiative.roster_ties),
            "the read kept the rules draft"
        );
        // The rules' commit writes the folder as the file holds it, the rule the DM edited and
        // the note the file gained; the folder draft stays.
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

        // Both drafts take a committed write as saved, even if the system could not
        // confirm it. A later edit of the same draft clears its warning.
        encounters.set_roster_ties(saved_rules.initiative.roster_ties);
        crate::file_batch::fail_folder_sync(true);
        encounters.save_run_settings(&active);
        crate::file_batch::fail_folder_sync(false);
        let rules = (
            encounters.settings_unsaved(),
            encounters.settings.rules_error.is_some(),
        );
        encounters.refresh_now(&active, &[]);
        crate::file_batch::fail_folder_sync(true);
        encounters.save_folder(CombatFolder::Runs, &active);
        crate::file_batch::fail_folder_sync(false);
        let folder = (
            encounters.folder_unsaved(CombatFolder::Runs),
            encounters
                .settings
                .folder(CombatFolder::Runs)
                .message()
                .is_some(),
        );
        assert_eq!(
            (rules, folder),
            ((false, true), (false, true)),
            "a save with a sync warning ends its draft and shows the warning"
        );
        encounters.refresh_now(&active, &[]);
        encounters.set_folder(CombatFolder::Runs, "Typed again");

        // A failed rules commit keeps its answer through a folder commit.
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

        // A field changed in the draft and in the file is a conflict: Save waits for the DM.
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
        // The discarded draft belongs to the value it would replace.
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
        // Two mistyped values both show a blank field. They are different edits.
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

    /// Restored behind the group editor, the encounter draft could be neither reached nor closed.
    #[test]
    fn undo_discard_waits_while_the_other_kind_of_draft_is_open() {
        let (_dir, active) = temp_campaign(campaign);
        let ctx = StateContext::new();
        let mut encounters = Encounters {
            discarded: Some(Draft::new()),
            group_draft: Some(GroupDraft::new()),
            ..Default::default()
        };
        // A repeated Discard from the closed editor cannot close the other editor or lose Undo.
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
    /// T12.12: a reader's or a scene's `Start fight` saves `Fight with <name>` with the party and
    /// the creature and starts its run. After the untouched run is closed, also after a restart,
    /// it starts that encounter again; once that one was run, a new one takes the next number.
    /// An NPC with no stat block opens the made-up form with its name. It is blocked as the
    /// editor's `Start fight` is, and then writes nothing.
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
        assert_eq!(source, Some(saved.id));
        // Close fight on an untouched Setup removes its file, and the app restarts.
        fs::remove_file(run.path().unwrap()).unwrap();
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert_eq!(
            encounters.run.as_ref().and_then(|run| run.source()),
            Some(saved.id)
        );
        assert!(
            !encounter("Fight with Bandit 2").exists(),
            "no second encounter"
        );
        // That one was run now, so the next fight is a new encounter.
        encounters.run = None;
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert!(encounters.run.is_some());
        assert!(encounter("Fight with Bandit 2").exists());
        // An encounter that was never run, with three bandits, is another fight: its rows bring
        // more than the press would save (`Slot::count`).
        let mut three = Draft::new();
        three.add(party, true);
        three.add(bandit, false);
        three.setup.roster[1].count = RowCount::new(3);
        three.name = "Fight with Bandit 3".into();
        three.save(&active, &[]).unwrap();
        let mut encounters = fresh();
        encounters.start_fight_with(&with_bandit, &active, &[]);
        assert_ne!(
            encounters.run.as_ref().and_then(|run| run.source()),
            Some(three.id),
            "Start fight does not reuse the fight with three bandits"
        );
        assert!(encounter("Fight with Bandit 4").exists());

        // An NPC with no stat block: the party, and the made-up form with its name.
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

        // An encounter of that name that holds other values is not what the click saves: a
        // starting HP on a slot, or another setting of the fight.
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

        // Review of PR 261: a party sheet written a moment before the click, before the next
        // content poll, is in the fight that the click saves.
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

        // Blocked as the editor's Start fight is, with its words, and nothing is written.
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

        // B4, E1: the plan's and the run's routes that would replace the open drafts are refused
        // in the owner while one is unsaved, each with that draft's reason, and keep every draft.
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
        // A changed group holds them too, with the group's own reason.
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
        // With nothing unsaved, New fight opens its draft.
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
        // The World picker writes a path for a creature without a key. Another Guard
        // makes the path necessary. Keep the original id-based case below too.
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

        // A file name shared by two campaign creatures is ambiguous. Removing one
        // leaves the campaign Guard, even when a book also has a Guard.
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
        // Neither the old label nor the creature's display name is its file.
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
        // A drop lands on the roster on screen (`Roster`), by its file in its folder, as that
        // roster's Add list offers it: here the encounter is open and a group too (a group
        // opened from the Session plan beside an encounter left open).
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
        // An NPC's name belongs to that row even when it uses the same stat block.
        // A second drop of the unmodified Guard only increases the new row.
        assert!(page.add_dropped(Roster::Encounter, &guard));
        assert!(page.add_dropped(Roster::Encounter, &guard));
        let guards = roster(&page);
        assert_eq!(guards.iter().map(Slot::count).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(guards[0], before[0]);
        // A party member: the group's Add list leaves it out, and a drop on the group does too.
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
        // The encounter adds to a group of its own: the NPC on its roster is offered there, and
        // lands there.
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
        // A note edited by hand can use a link in place of the saved id.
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
        // A crash between the first Save and the next checkpoint must not recreate it.
        let mut interrupted: Draft = serde_json::from_value(before_first_save).unwrap();
        interrupted.resume(snapshot);
        assert_eq!(interrupted.path, d.path);
        assert!(!interrupted.dirty());
        assert!(snapshot.creatures.iter().any(|c| c.id == pc && c.party));
        assert!(snapshot.templates.iter().any(|t| t.path == d.path));
        assert!(dir.path().join("Campaign.md").exists());
        // F1: a roster with no character weighs against the campaign's party: every party copy,
        // also one whose note cannot be read. Two saved sheets at level 3 give 300 / 450 / 800.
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
        // One sheet cannot be read: the party is not one character smaller, its level is not
        // known, so the word does not show.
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
        // Both kinds: a member made by hand joins the linked copies. Three at level 3 give
        // 450 / 675 / 1200.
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
        // Finding 9 of the review of PR 1110: with combat sync on, the linked copy's roster row
        // leaves its HP to D&D Beyond, and the member made by hand keeps Starting HP and Temp
        // HP: the roster asks the test Begin combat asks (`Creature::synced_sheet`).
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

    /// A member made on the Party page, as the page writes it.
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

    /// T7: a campaign with no D&D Beyond link and only members made by hand has a party: they
    /// weigh the difficulty by their levels, a new fight starts with them, and Begin combat takes
    /// their HP, AC and initiative bonus. A hand-made note outside the Characters folder is not
    /// a member, as the Party page does not read it.
    #[test]
    fn a_party_made_by_hand_weighs_and_begins_a_fight() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaign = campaign(dir.path());
        campaign.dndbeyond_campaign_id = None;
        let ana = hand_member(dir.path(), "Ana", "3");
        let bex = hand_member(dir.path(), "Bex", "3");
        // Copies outside the folder: one at the top, one moved to a `Characters` folder
        // elsewhere, and one there that Splat cannot read. None of them is a member.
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
        // A creature of CR 1 (200 XP), for a row's Count in the difficulty.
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
        // A row's Count weighs that many of its creature, as Start fight makes that many: three
        // scouts are 600 XP, and the summary says `3 × Scout`.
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

        // Finding 2 of the review of PR 1110: in and after the fight she is a party member, as a
        // linked copy is (`encounter_run::is_player`). Damage takes her to 7 HP.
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
        // The party bar and the DM screen's party tile read her HP from the fight.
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
        // The next fight starts her where this one left her, by the rule of every player
        // (`Participant::carry_over`): the HP at the end of the session's last fight, unless a
        // long rest since restored everyone or the encounter sets a starting HP.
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
        // Switching sessions before Begin combat follows that session's rest.
        // A correction to Bex and an explicit starting value both stay.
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
    /// X2, review 290: a typed reason with no name known still says what is not known.
    #[test]
    fn review290_unnamed_missing_level_still_has_a_reason() {
        let missing = crate::difficulty::Missing {
            what: crate::difficulty::Unknown::Level,
            at: vec![0],
            names: Vec::new(),
        };
        let difficulty = crate::difficulty::Difficulty {
            missing: Some(missing),
            ..Default::default()
        };
        let shown =
            crate::difficulty::Line::roster(&difficulty, crate::difficulty::Summary::default())
                .fit(|_| true)
                .map(|fitted| fitted.text());
        assert_eq!(
            shown.as_deref(),
            Some("Level not known"),
            "A typed missing-level result must not disappear when its name is unavailable"
        );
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
        // A section with more than a list stays in the notes, where nothing in it is lost.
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
        // A Loot section between others keeps its place, and a second one stays as written.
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
        // A Loot heading typed in the notes would be lost, so the save says so.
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
    fn a_stat_row_changes_and_a_missing_one_is_said() {
        let mut text = "| ` armor_class ` | ` 11 ` |  |\n| ` max_hp ` | ` 68 ` |  |\n".to_owned();
        assert!(set_table_value(&mut text, "max_hp", "90"));
        assert_eq!(
            text,
            "| ` armor_class ` | ` 11 ` |  |\n| ` max_hp ` | ` 90 ` |  |\n"
        );
        assert!(!set_table_value(&mut text, "speed", "30"));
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
        // A restart keeps raw and invalid input in each editor without saving an object.
        d.body.loaded("Open with the owl");
        d.setup.roster[0]
            .overrides
            .insert("note".into(), "Limp".into());
        d.groups.push(GroupDraft::for_encounter(d.id));
        let mut page = Encounters {
            active: Some(campaign.clone()),
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            draft: Some(d),
            ..Default::default()
        };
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

        // FF7: the file goes while the draft is open. The red choice says what it removes, its
        // result says what was lost, and Undo remove gives the draft back (through the model
        // the GPUI page draws: `encounter_disk`, `encounter_disk_choice`, the list's footer).
        fs::remove_file(&path).unwrap();
        draft.body.loaded("My later words");
        assert!(draft.save(&campaign, &[]).is_err());
        assert!(draft.recovery.file_gone());
        let name = draft.name.clone();
        let mut editor = Encounters {
            // The kept results are the campaign's (`KeptOwner`).
            active: Some(campaign.clone()),
            draft: Some(draft),
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Default::default()
        };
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
    fn fmt_f2_creature_editor_preserves_bytes_outside_the_hp_cell() {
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
            text.replace("| Hit Points | 22", "| Hit Points | 23")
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
        // A new campaign uses the built-in package, so those rows need no source suffix.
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
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(draft),
            ..Default::default()
        };
        assert!(editor.start_run(&campaign, &[]).is_err());
        // A party row brings its one character, whatever its Count says (`RowCount::brings`).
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
        // iter-24-B AB1, FB1: Save encounter writes the notes to the encounter and, in the same
        // step, to the open run's Prep. The run's combat state (damage, a condition) and its
        // setup details stay, and the encounter keeps its roster.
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
        // Row 6: a fight that goes on blocks the next Start fight, with its reason. Once it has
        // ended, Start fight closes it (History keeps it) and starts the next one.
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
        // A Start that the new fight refuses leaves the ended fight open: the new one is
        // decided first.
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
    /// The missing-creature message takes its tone from the kind of fault, where `validate` finds it.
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
        // The row says the same fault in the same tone, and so does the save row's word (R41).
        assert!(invalid.tone == missing_creature_tone(None));
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        // The footer says it in that tone too, by the footer's one rule for refusals.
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
        // The validation words for an absent package can be identical to a deletion.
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
        // The fault ends when the row goes: no message stays behind.
        let roster = encounters.draft.as_ref().unwrap().setup.roster.clone();
        encounters.draft.as_mut().unwrap().setup.roster.clear();
        encounters.refresh_validation_error(true);
        assert!(encounters.error.is_none());
        let mut draft = encounters.draft.take().unwrap();
        draft.setup.roster = roster;
        // A file that cannot be read is an error, in the message and in the row.
        let broken = original.replace("splat_name: Cinder Wolf", "splat_name: [Cinder Wolf");
        fs::write(&file, broken).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let invalid = draft.validate(&snapshot).unwrap_err();
        assert!(invalid.tone == Tone::Error, "{invalid:?}");
        let unread = snapshot
            .catalogue
            .unreadable_ref(draft.setup.roster[0].creature.as_ref().unwrap());
        assert!(invalid.tone == missing_creature_tone(unread));
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        assert_eq!(missing_creature_mark(unread).0, icons::ERROR);
        // The footer says it as an error too, and a failed act is an error even when its words
        // end with a refusal's.
        assert_eq!(
            EditorMessage::Refused(invalid.clone()).fault(),
            EncounterFault::Failed(invalid.text.clone())
        );
        let failed = format!("The file did not save. {}", invalid.text);
        assert_eq!(
            EditorMessage::Failed(failed.clone()).fault(),
            EncounterFault::Failed(failed)
        );
        // Issue #530 (2): a row renamed "Guard" keeps the next step on its Library entry. The
        // page keeps the creature's known name across reads, as for a deleted one.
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
        // Round 23 AD2: two files that claim one identity are a warning, as Library shows them,
        // in the message and in the row. The fight stays blocked until the identity is clear.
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
        assert!(invalid.tone == missing_creature_tone(duplicate));
        assert_eq!(invalid.diagnosis().tone(), Some(invalid.tone));
        assert_eq!(missing_creature_mark(duplicate).0, icons::WARN);
        // Issue #530 (1): Start's answer says the duplicate in its own warning, not as a file
        // that cannot be read (an error).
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

    /// FD7 family: an encounter's faults name the roster row as the DM sees it, never its key or a
    /// stored field name.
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
        assert!(draft.setup.roster[1].key.starts_with("actor_"));
        // Issue #530 (item 4): every fault that refuses Start has its typed answer, in the
        // `No fight started from …` form.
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
        // A fault found when the fight starts names the row too.
        let mut editor = Encounters {
            active: Some(active.clone()),
            draft: Some(draft),
            ..Default::default()
        };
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
    fn the_add_pane_says_where_party_members_come_from_in_plain_words() {
        for code in ["local", "copies", "cop", "binding", "slot"] {
            assert!(!PARTY_SOURCE.contains(code), "{PARTY_SOURCE}");
            assert!(!PARTY_FROM_CAMPAIGN.contains(code), "{PARTY_FROM_CAMPAIGN}");
        }
        assert!(
            PARTY_FROM_CAMPAIGN
                .ends_with("This editor adds party members from the sheets Splat saved last.")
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
        // Cut the row back to two cells, as a hand edit in Obsidian can.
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
        // A link can show a UUID. The warning still names the creature.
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
        // FC3: the reader leaves the unread row out of the roster; its fault says where it
        // stands, after the one row that reads, so the roster shows it in its place.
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
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(draft),
            ..Default::default()
        };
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
        // History says why an older fight cannot go on, and keeps that answer only while the
        // same run is at this path. Outside Splat, the fight that was played last takes the
        // file; once the list is read again, History offers Continue fight for it.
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
        // Ruling L9, early review F1 of PR 444: the revision of the saved-run facts, which the
        // Add results' words key by, holds on a poll with no change, and moves when the run
        // list is read again or a run opens.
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
        // No action can pair the old summary with the ID of the file now at its path.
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
        // Review F2 of PR 444: an unchanged poll copies no timeline fact (no run name).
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
        // Review of PR 1080: the open fight is known by its file and its id. Another fight
        // that a sync put at its path is not it, so its editor offers no `Back to fight`.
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

        // Continue fight is refused while another run is open, and changes nothing.
        editor.error = None;
        editor.continue_saved_run(&path, &campaign);
        assert_eq!(editor.error_text(), Some(BLOCKED_BY_RUN));
        assert_eq!(editor.run().unwrap().live_info().unwrap().id, current);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        // With the slot free, it opens that run, and the app answers by the rule with the
        // Timeline. A run opened this way has no answer yet, and that is not a yes: with no
        // event for this fight, the run says why and stays ended.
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
            let act = run
                .page
                .take_unend()
                .expect("Continue fight waits for the rule");
            run.unend(act, timeline);
        };
        answer(&mut editor, &mut timeline);
        let run = editor.run().unwrap();
        assert!(run.ended());
        assert!(run.continue_blocked.is_some_and(|reason| {
            reason.starts_with("This fight cannot go on: it is not on the Timeline")
        }));
        // Review of PR 666 (P1): with an edit that waits for its save over a Timeline.md that
        // changed on disk, the refusal says so, and the app's next working-out (the new run
        // changed its key) keeps it until the save settles the file.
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
        editor.follow_continue_rule(&timeline);
        assert_eq!(
            reason(&editor),
            None,
            "the save settles it, and the answer ends"
        );
        // Review of PR 733 (P2): with the content index the app gives the run, the answer says
        // the encounter was deleted while no encounter has its id. A change to another
        // encounter keeps it; the encounter restored ends it, on the app's every-frame check
        // with the rule's key unchanged.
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
        run.came_from(fight);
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
        // On the Timeline as the fight that was played last, it goes on, on the round it
        // ended in.
        let fact = editor.run().unwrap().timeline_fact();
        timeline.record_run(&fact, None, true);
        editor.continue_saved_run(&path, &campaign);
        answer(&mut editor, &mut timeline);
        let run = editor.run().unwrap();
        assert_eq!(run.continue_blocked, None);
        assert_eq!(run.path(), Some(path.as_path()));
        assert_eq!(run.state_words(false), "Round 3");
        let steps = |editor: &mut Encounters| {
            editor.run_mut().unwrap().autosave();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            saved["undo"]["steps"].as_array().unwrap().len()
        };
        let seen = splat_campaign::changes::Seen::begin([(
            path.parent().unwrap(),
            &splat_campaign::changes::ANY,
        )]);
        assert_eq!(steps(&mut editor), 1, "one step, which Undo takes back");
        // The same action on the open run does nothing more to a fight that is live.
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
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(draft),
            ..Default::default()
        };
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
        // R41: the snapshot holds the typed cause, a folder that is not there; it is said by the
        // footer and the lists, never again as a content issue.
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

        // AB1 (Astra review of PR 259): on a first load, with nothing known about earlier runs,
        // a run folder whose parent cannot be looked in is unread, not "never made"; a folder
        // that is simply not there is still the empty case.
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
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(draft),
            ..Default::default()
        };
        let run = editor.start_run(&campaign, &[]).unwrap();
        let path = run.path().unwrap().to_path_buf();
        editor.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        assert_eq!(editor.paused_run().unwrap().path, path);
        // Issue #1041: the editor's head (`editor_frame`, each draw) finds the draft's run by its
        // encounter, and by name only among saves that name no encounter: 50 paused runs of
        // this encounter (Start another) and one ended run of no encounter under its name are
        // never visited for the name.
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
            setup: false,
            saved_at: None,
            unsent: vec![],
            seen: None,
        };
        let mut copies: Vec<_> = (0..50)
            .map(|n| paused(n, Some(id), crate::encounter_run::Standing::Unfinished))
            .collect();
        copies.push(paused(50, None, crate::encounter_run::Standing::Ended));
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
        let mut page = Encounters {
            active: Some(campaign.clone()),
            draft: Some(Draft::new()),
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Default::default()
        };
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
        // The Roster with the former header, without Count, as Splat wrote it before. Saved
        // formats advance once: the campaign's load converts it (`former`), each row's
        // Count 1, and nothing else changes; a second load changes no bytes.
        let file = dir.path().join(&d.path);
        let counted = fs::read_to_string(&file).unwrap();
        let uncounted = counted
            .replace("| Side | Count | Creature |", "| Side | Creature |")
            .replace(
                "| --- | --- | --- | --- | --- | --- |",
                "| --- | --- | --- | --- | --- |",
            )
            .replace("| enemies | 1 |", "| enemies |");
        assert_ne!(uncounted, counted);
        fs::write(&file, &uncounted).unwrap();
        // A file that changed since the load read it stays as it is, and is named.
        let read = splat::content::read_folder(dir.path()).unwrap();
        let edited = format!("{uncounted}\nThe DM's edit.\n");
        fs::write(&file, &edited).unwrap();
        let kept = splat_campaign::former::convert(dir.path(), &read);
        assert_eq!(
            (kept.changed, kept.kept.len()),
            (0, 1),
            "the changed file is named: {kept:?}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), edited, "its words stay");
        fs::write(&file, &uncounted).unwrap();
        Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            counted,
            "the load adds the Count column, and nothing else"
        );
        Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), counted, "once");
        let opened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(opened.setup, d.setup, "the rows read as before");
        // Count 3: the row brings three, by the rule a group's member has (`keyed`). The save
        // writes the Count column.
        let mut d = opened;
        d.setup.roster[1].count = RowCount::new(3);
        // The Captain's row has the key the Rivals' first copy would have: the run still gives
        // each participant its own key (`encounter_run::keyed`), so each rolls on its own.
        d.setup.roster[0].key = format!("{}_1", d.setup.roster[1].key);
        d.save(&campaign, &[]).unwrap();
        let reopened = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(reopened.setup, d.setup, "the block survives its note");
        assert!(
            fs::read_to_string(dir.path().join(&d.path))
                .unwrap()
                .contains("| Side | Count | Creature | Name | Changes | Note |")
        );
        let editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(reopened),
            ..Default::default()
        };
        let mut run = editor.start_run(&campaign, &[]).unwrap();
        let rolls = run.individual_roll_keys();
        let apart: BTreeSet<&String> = rolls.iter().collect();
        assert_eq!(apart.len(), 4, "four participants, four rolls: {rolls:?}");
        let path = dir.path().join(&d.path);
        let text = fs::read_to_string(&path).unwrap();
        // The run holds what it began with. A later edit of the file changes nothing in it.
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
        // Nothing is written back.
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
        assert!(key.starts_with("actor_"));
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
            // The row as the DM sees it, never its stored key.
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
        // Review of PR 1080: Start fight asks the roster's count of rows, in Ready and in
        // History alike: one creature, on a side the DM named, is enough.
        d.setup.roster[0].overrides = Mapping::new();
        d.setup.roster[0].side = "rivals".into();
        // Keep in Ready, so the played encounter is in both lists.
        d.setup.repeatable = true;
        d.keep_sides();
        assert_eq!(d.setup.sides["rivals"]["hostile_to"], yaml("[party]"));
        d.setup
            .sides
            .insert("rivals".into(), yaml("{hostile_to: [enemies]}"));
        d.save(&campaign, &[]).unwrap();
        let file = dir.path().join(&d.path);
        let neutral = fs::read_to_string(&file).unwrap();
        let old = neutral.replace(">   side_rules: 1\n", "");
        assert_ne!(old, neutral, "the saved declaration has a version");
        fs::write(&file, &old).unwrap();
        Snapshot::load(&campaign, &[]).unwrap();
        let converted = fs::read_to_string(&file).unwrap();
        assert_ne!(converted, old, "campaign load converts the former sides");
        let mut d = Draft::open(dir.path(), &d.path).unwrap();
        assert_eq!(
            d.setup.sides["rivals"]["hostile_to"],
            yaml("[enemies, party]")
        );
        Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            converted,
            "convert once"
        );
        sides::set(&mut d.setup.sides, "rivals", false);
        d.save(&campaign, &[]).unwrap();
        Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(
            Draft::open(dir.path(), &d.path).unwrap().setup.sides["rivals"]["hostile_to"],
            yaml("[enemies]")
        );
        let mut page = Encounters {
            active: Some(campaign.clone()),
            draft: Some(Draft::open(&campaign.path, &d.path).unwrap()),
            ..Default::default()
        };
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
        let saved =
            splat_session_records::rewards::rewards(run.path().unwrap(), campaign.id, run.id())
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
        let mut book = crate::timeline::Book::default();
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
        // iter-26-B FL2: the members in a group's form: each with its count, also one, joined
        // by commas, so ` · ` separates facts only; a renamed member names its base.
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
        // G118: the Ready row's line from the roster as the list loads it. No creature here has
        // a known XP; each is shown, the renamed one too, so none is named after the reason.
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let (catalogue, known) = (&snapshot.catalogue, &snapshot.known_creature_names);
        // This campaign has no party, so the reason is put in by hand, with each foe named as
        // `roster_difficulty` names it (`roster_name`): the renamed wolf is `Alpha`.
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
        // Where the summary gave way, the members it no longer shows follow the reason.
        assert_eq!(
            line(56),
            "1 × Alpha (as Wolf), 1 × Rival, … · XP not known: Wolf"
        );
        // R31 groups by structured parts, never printed words (re-check of PR 390): `Bat`
        // renamed `Wolf` and a creature named `Wolf (as Bat)` print alike but stay two members,
        // so where both gave way and `A` stays, the reason names both.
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
        let editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(Draft::open(dir.path(), &d.path).unwrap()),
            ..Default::default()
        };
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
    fn combat_sync_is_on_unless_an_encounter_says_off_and_older_notes_do_not_change() {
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
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            draft: Some(draft),
            ..Default::default()
        };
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
