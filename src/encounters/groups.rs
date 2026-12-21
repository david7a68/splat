//! Encounter groups: their notes, their editor and what a fight can add.

#![allow(deprecated)]
use super::{ActFault, AddAs, Creature, EditorPane, Encounters, FreshRead, Snapshot, recovery};
use crate::design::memo::Revised;
use crate::design::text_draft::KeptCompare;
use crate::state_context::StateContext;
use crate::{
    content_workspace::{CampaignDocument, Catalogue, EntryRef},
    design::{self, Tone},
    difficulty::creature_xp,
    encounter_run::{FaultKind, GroupMember, MemberFault, RunGroup},
    library::note_path,
    persistence::{Campaign, Module},
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    Entry,
    encounter_group::{EncounterGroup, MAX_COUNT},
    links::same_name,
    overrides::{Base, Change, MAX_NAME, Overrides, Resolved, same_condition},
    sides::{self, Role, Sides},
};
use splat_campaign::file_batch::Print;
use splat_content_ui::note_draft::NoteBody;
use std::{fs, sync::Arc};
use uuid::Uuid;

#[path = "groups/view.rs"]
pub mod view;
pub use view::{GroupFields, MemberRow};

#[cfg(test)]
const FOLDER: &str = "Encounter Groups";
const DEFAULT_SIDE: &str = "enemies";
macro_rules! any_encounter {
    () => {
        "Any encounter"
    };
}
pub const ANY_ENCOUNTER: &str = any_encounter!();
const MISSING_ENCOUNTER: &str = "Deleted encounter";
const GONE_ENCOUNTER: &str = concat!(
    "Its encounter was deleted, so no fight offers this group. Choose another encounter, or ",
    any_encounter!(),
    "."
);
const GONE_BESIDE_SAVE: &str = "Its encounter was deleted. See Belongs to.";
const MEMBER_BESIDE_SAVE: &str = "A creature here cannot be saved. See its row.";
pub(crate) const ENCOUNTER_DELETED: &str = "Encounter deleted";

fn one() -> u64 {
    1
}

#[derive(Clone, Copy, Debug)]
struct MemberId(Uuid);

impl Default for MemberId {
    fn default() -> Self {
        Self(Uuid::new_v4())
    }
}

impl PartialEq for MemberId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct MemberDraft {
    #[serde(skip)]
    id: MemberId,
    #[serde(skip)]
    rejected: super::RejectedNumbers,
    creature: EntryRef,
    #[serde(default = "one")]
    count: u64,
    #[serde(default, skip_serializing_if = "Mapping::is_empty")]
    overrides: Mapping,
    #[serde(flatten)]
    extra: Mapping,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct GroupSetup {
    side: String,
    #[serde(default, skip_serializing_if = "Sides::is_empty")]
    sides: Sides,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encounter: Option<EntryRef>,
    members: Vec<MemberDraft>,
    #[serde(flatten)]
    extra: Mapping,
}

mod with_member_ids {
    use super::*;
    use std::collections::BTreeMap;

    pub(super) fn serialize<S: serde::Serializer>(
        setup: &GroupSetup,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let keys: Vec<_> = setup.members.iter().map(|member| member.id.0).collect();
        let numbers: BTreeMap<_, _> = setup
            .members
            .iter()
            .filter(|member| !member.rejected.is_empty())
            .map(|member| (member.id.0, &member.rejected))
            .collect();
        (setup, keys, numbers).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        de: D,
    ) -> Result<GroupSetup, D::Error> {
        type Saved = (
            GroupSetup,
            Vec<Uuid>,
            BTreeMap<Uuid, super::super::RejectedNumbers>,
        );
        let (mut setup, keys, mut numbers) = Saved::deserialize(de)?;
        for (member, key) in setup.members.iter_mut().zip(keys) {
            member.id = MemberId(key);
            member.rejected = numbers.remove(&key).unwrap_or_default();
        }
        Ok(setup)
    }
}

const EMPTY_REASON: &str = "Add a creature first.";

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct GroupDraft {
    #[serde(skip)]
    recovery: super::disk::Recovery,
    id: Uuid,
    path: String,
    #[serde(with = "recovery::Origin")]
    origin: design::save_row::DraftOrigin,
    baseline: Option<String>,
    source: String,
    #[serde(skip)]
    member_lines: Vec<usize>,
    name: String,
    #[serde(with = "with_member_ids")]
    setup: GroupSetup,
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::note"
    )]
    notes: NoteBody,
    saved_name: String,
    saved_setup: GroupSetup,
    #[serde(
        serialize_with = "recovery::words",
        deserialize_with = "recovery::saved"
    )]
    saved_notes: Revised<String>,
    #[serde(skip)]
    same_notes: KeptCompare,
    #[serde(skip)]
    flags: Vec<splat::content::layout::Flag>,
    #[serde(skip)]
    member_new: Vec<MemberUndo>,
    #[serde(skip)]
    reveal_added: Option<String>,
    #[serde(skip)]
    pub(super) drop_refusal: Option<super::model::RefusedDrop>,
    #[serde(skip)]
    pub(super) results_ended: bool,
    results_key: super::results_key::ResultsKey,
    #[serde(skip)]
    untouched_copy: Option<Arc<()>>,
    #[serde(skip, default = "next_revision")]
    revision: u64,
    #[serde(skip)]
    members_saved: Option<bool>,
}

mod refusal {
    use super::{FaultKind, RefusalPlace, Tone, Uuid, design};

    #[derive(Clone, Debug, PartialEq)]
    pub(in crate::encounters) struct Refusal {
        text: String,
        place: RefusalPlace,
        diagnosis: Box<design::save_row::Diagnosis<'static>>,
        row: Option<Box<str>>,
    }

    impl Refusal {
        pub(in crate::encounters) fn footer(&self) -> Option<&str> {
            (self.place == RefusalPlace::Footer).then_some(self.text.as_str())
        }

        pub(in crate::encounters) fn refused(text: impl Into<String>, place: RefusalPlace) -> Self {
            let text = text.into();
            Self {
                diagnosis: Box::new(design::save_row::Diagnosis::refused(text.clone())),
                text,
                place,
                row: None,
            }
        }

        pub(in crate::encounters) fn missing(text: impl Into<String>, place: RefusalPlace) -> Self {
            let text = text.into();
            Self {
                diagnosis: Box::new(design::save_row::Diagnosis::missing(text.clone())),
                text,
                place,
                row: None,
            }
        }

        pub(in crate::encounters) fn in_row(
            text: impl Into<String>,
            kind: FaultKind,
            member: Uuid,
            row: &str,
        ) -> Self {
            let place = RefusalPlace::Member(member);
            let refusal = match kind.tone() {
                Tone::Error => Self::refused(text, place),
                _ => Self::missing(text, place),
            };
            Self {
                row: Some(row.into()),
                ..refusal
            }
        }

        pub(in crate::encounters) fn row(&self) -> Option<&str> {
            self.row.as_deref()
        }

        pub(in crate::encounters) fn incomplete(
            text: impl Into<String>,
            place: RefusalPlace,
        ) -> Self {
            let text = text.into();
            Self {
                diagnosis: Box::new(design::save_row::Diagnosis::incomplete(text.clone())),
                text,
                place,
                row: None,
            }
        }

        pub(in crate::encounters) fn text(&self) -> &str {
            &self.text
        }

        pub(in crate::encounters) fn place(&self) -> RefusalPlace {
            self.place
        }

        pub(in crate::encounters) fn diagnosis(&self) -> &design::save_row::Diagnosis<'static> {
            &self.diagnosis
        }

        pub(in crate::encounters) fn named(
            &self,
            words: String,
        ) -> design::save_row::Diagnosis<'static> {
            use design::save_row::{Diagnosis, InvalidCause};
            match self.diagnosis.cause() {
                Some(InvalidCause::Incomplete) => Diagnosis::incomplete(words),
                Some(InvalidCause::Missing) => Diagnosis::missing(words),
                _ => Diagnosis::refused(words),
            }
        }

        pub(in crate::encounters) fn tone(&self) -> Tone {
            self.diagnosis.tone().unwrap_or(Tone::Error)
        }
    }
}
pub(super) use refusal::Refusal;

fn unresolved_member(catalogue: &Catalogue, reference: &EntryRef) -> (FaultKind, &'static str) {
    if super::creature_unreadable(catalogue, reference) {
        (FaultKind::Unreadable, "its file cannot be read")
    } else {
        (FaultKind::NotInPackages, "not in this campaign’s packages")
    }
}

fn member_ref(reference: &splat::content::Reference) -> EntryRef {
    match reference {
        splat::content::Reference::Id(id) => EntryRef::id(*id),
        splat::content::Reference::Key(key) => EntryRef {
            id: None,
            key: Some(key.clone()),
            link: None,
        },
    }
}

#[derive(Clone, Copy)]
enum MemberIssue<'a> {
    Reference(FaultKind, &'static str),
    InvalidChange(&'a Entry, &'a str),
    CannotJoin(&'a Entry, &'static str),
}

#[derive(Clone, Copy)]
enum MemberSource<'a> {
    Found(&'a Entry, &'a Creature),
    Unavailable(Option<&'a Entry>, FaultKind, &'static str),
}

struct MemberAssessment<'a> {
    source: MemberSource<'a>,
    changed: Result<Option<Resolved>, String>,
}

impl MemberAssessment<'_> {
    fn entry(&self) -> Option<&Entry> {
        match self.source {
            MemberSource::Found(entry, _) => Some(entry),
            MemberSource::Unavailable(entry, ..) => entry,
        }
    }

    fn eligible(&self) -> Result<&Entry, MemberIssue<'_>> {
        let (entry, creature) = match self.source {
            MemberSource::Found(entry, creature) => (entry, creature),
            MemberSource::Unavailable(_, kind, cause) => {
                return Err(MemberIssue::Reference(kind, cause));
            }
        };
        if creature.linked {
            return Err(MemberIssue::CannotJoin(entry, LINKED_CAUSE));
        }
        let changed = self
            .changed
            .as_ref()
            .map_err(|error| MemberIssue::InvalidChange(entry, error))?;
        if super::max_hp(entry, changed.as_ref()).is_none_or(|hp| hp <= 0) {
            return Err(MemberIssue::CannotJoin(entry, NO_MAX_HP_CAUSE));
        }
        Ok(entry)
    }
}

fn assess_member<'a>(
    snapshot: &'a Snapshot,
    reference: &EntryRef,
    side: &str,
    overrides: Result<&Overrides, &str>,
) -> MemberAssessment<'a> {
    let catalogue = &snapshot.catalogue;
    let entry = view::entry_of(snapshot, reference);
    let source = if let Some(entry) = entry
        && let Some(creature) = snapshot.creature_by_id(entry.id)
    {
        MemberSource::Found(entry, creature)
    } else {
        let (kind, cause) = if entry.is_none() && missing_known(snapshot, reference) {
            (FaultKind::NotInPackages, super::MISSING_CREATURE)
        } else {
            unresolved_member(catalogue, reference)
        };
        MemberSource::Unavailable(entry, kind, cause)
    };
    let changed = match (entry, overrides) {
        (Some(entry), Ok(overrides)) if !overrides.is_empty() => {
            overrides.resolve_for(entry, side).map(Some)
        }
        (Some(_), Err(error)) => Err(error.to_owned()),
        _ => Ok(None),
    };
    MemberAssessment { source, changed }
}

fn gone_encounter() -> Refusal {
    Refusal::missing(GONE_ENCOUNTER, RefusalPlace::BelongsTo)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RefusalPlace {
    Footer,
    SaveRow,
    BelongsTo,
    Member(Uuid),
}

#[derive(Clone)]
pub(super) enum MemberUndo {
    Added {
        member: MemberDraft,
        name: String,
        whole: bool,
    },
    Moved {
        member: MemberDraft,
        place: super::RowPlace<Uuid>,
        name: String,
    },
    Replaced(Replaced),
    Removed {
        index: usize,
        member: MemberDraft,
        name: String,
    },
}

impl MemberUndo {
    pub(super) fn row_id(&self) -> Uuid {
        match self {
            Self::Added { member, .. }
            | Self::Moved { member, .. }
            | Self::Removed { member, .. } => member.id.0,
            Self::Replaced(result) => result.member.0,
        }
    }

    pub(super) fn words(&self, group: &str) -> String {
        let destination = if group.trim().is_empty() {
            String::new()
        } else {
            format!(" to {group}")
        };
        match self {
            Self::Added {
                member,
                name,
                whole: false,
            } if member.count > 1 => {
                format!(
                    "Added “{name}”{destination}. Count is now {}.",
                    member.count
                )
            }
            Self::Added { name, .. } => format!("Added “{name}”{destination}."),
            Self::Moved { name, .. } => format!("Moved “{name}”."),
            Self::Replaced(result) => result.words.clone(),
            Self::Removed { name, .. } => format!("Removed “{name}”."),
        }
    }
    pub(super) fn step(&self, place: Option<String>) -> design::outcome::UndoStep {
        use design::outcome::{UndoStep, Verb};
        match self {
            Self::Added { name, .. } => super::row_step(Verb::Add, name, place),
            Self::Moved { name, .. } => super::row_step(Verb::Move, name, place),
            Self::Replaced(result) => UndoStep::of(Verb::Replace, result.name.clone()),
            Self::Removed { name, .. } => UndoStep::of(Verb::Remove, name.clone()),
        }
    }
    pub(super) fn holds(&self, draft: &GroupDraft) -> bool {
        match self {
            Self::Added { member, .. } | Self::Moved { member, .. } => {
                draft.unchanged_member(member).is_some()
            }
            Self::Replaced(result) => draft.replaced_member(result).is_some(),
            Self::Removed { .. } => true,
        }
    }
}

#[derive(Clone)]
pub(super) struct Replaced {
    member: MemberId,
    name: String,
    before: EntryRef,
    after: EntryRef,
    words: String,
}

pub(super) fn free_name<'a>(base: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let names: std::collections::HashSet<_> = taken
        .map(|name| splat::content::links::fold(name.trim()))
        .collect();
    let base = base.trim();
    let mut name = base.to_owned();
    let mut number = 1;
    while names.contains(&splat::content::links::fold(&name)) {
        number += 1;
        name = format!("{base} {number}");
    }
    name
}

impl GroupDraft {
    pub(super) fn resume(&mut self, snapshot: &Snapshot) {
        if let Some((path, text)) = recovery::file(snapshot, self.id)
            && self.baseline.as_ref() != Some(&text)
        {
            if self
                .setup
                .members
                .iter()
                .all(|member| member.rejected.is_empty())
                && self.write_text(snapshot).as_ref() == Ok(&text)
            {
                self.path = path.into();
                self.saved_text(&text);
                return;
            }
            if self.baseline.is_none() {
                self.path = path.into();
                self.baseline = Some(self.source.clone());
                self.origin = design::save_row::DraftOrigin::Saved;
            }
        }
        if let Ok(entry) = Entry::parse(&self.path, &self.source) {
            self.flags = entry.flags.clone();
            self.reread_lines();
        }
    }
    pub(super) fn new() -> Self {
        let id = crate::hermetic::new_uuid();
        let name = "New group".to_owned();
        let setup = GroupSetup {
            extra: Mapping::new(),
            side: DEFAULT_SIDE.into(),
            sides: Sides::default(),
            encounter: None,
            members: Vec::new(),
        };
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter_group\nsplat_name: New group\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n"
        );
        Self::from_source(id, source, name, setup, String::new())
    }
    pub(super) fn for_encounter(encounter: Uuid) -> Self {
        let mut draft = Self::new();
        draft.setup.encounter = Some(EntryRef::id(encounter));
        draft
    }
    pub(super) fn open(
        root: &std::path::Path,
        path: &str,
        snapshot: Option<&Snapshot>,
    ) -> Result<Self, String> {
        let file = note_path(root, path).map_err(|reason| format!("{path}: {reason}"))?;
        let text = fs::read_to_string(file)
            .map_err(|e| splat_content::file_fault::FileFault::read(path, &e).message())?;
        let mut entry = Entry::parse(path, &text).map_err(|reason| format!("{path}: {reason}"))?;
        if entry.kind != "encounter_group" {
            return Err(format!("{path} is not an encounter group."));
        }
        if let Some(snapshot) = snapshot {
            if snapshot
                .catalogue
                .campaign_files
                .as_ref()
                .and_then(|folder| folder.note(path))
                .is_some_and(|listed| listed.id != entry.id)
            {
                return Err(format!(
                    "{path} now holds a different group. Reload the list."
                ));
            }
            splat::content::list_formats::resolve(&mut entry, &snapshot.group_links, "");
        }
        let setup: GroupSetup =
            serde_yaml_ng::from_value(entry.fields["splat_encounter_group"].clone())
                .map_err(|e| format!("{path} needs repair in Library → Campaign only: {e}"))?;
        let notes = splat::content::list_formats::prose(&entry);
        Ok(Self {
            path: path.into(),
            origin: design::save_row::DraftOrigin::Saved,
            baseline: Some(text.clone()),
            member_lines: splat::content::list_formats::group_member_lines(&text, &entry.flags),
            flags: entry.flags.clone(),
            ..Self::from_source(entry.id, text, entry.name.clone(), setup, notes)
        })
    }

    fn from_source(
        id: Uuid,
        source: String,
        name: String,
        setup: GroupSetup,
        notes: String,
    ) -> Self {
        Self {
            recovery: Default::default(),
            id,
            path: format!("{id}.md"),
            origin: design::save_row::DraftOrigin::New,
            baseline: None,
            member_lines: Vec::new(),
            flags: Vec::new(),
            source,
            member_new: Vec::new(),
            reveal_added: None,
            drop_refusal: None,
            results_ended: false,
            results_key: super::results_key::ResultsKey::new(),
            untouched_copy: None,
            revision: next_revision(),
            members_saved: None,
            saved_name: name.clone(),
            name,
            saved_setup: setup.clone(),
            setup,
            saved_notes: Revised::new(notes.clone()),
            same_notes: KeptCompare::default(),
            notes: NoteBody::new(&notes),
        }
    }
    pub(super) fn title(&self) -> &str {
        self.name.trim()
    }
    pub(super) fn name(&self) -> String {
        self.name.clone()
    }
    pub(super) fn id(&self) -> Uuid {
        self.id
    }
    pub(super) fn take_member_new(&mut self) -> Vec<MemberUndo> {
        std::mem::take(&mut self.member_new)
    }
    pub(super) fn results_key(&self) -> Uuid {
        self.results_key.id()
    }
    pub(super) fn results_watch(&self) -> super::results_key::KeyWatch {
        self.results_key.watch()
    }
    pub(super) fn set_owner(&mut self, owner: Option<EntryRef>) {
        self.setup.encounter = owner;
        self.touch();
    }
    pub(super) fn touch(&mut self) {
        self.untouched_copy = None;
        self.invalidate_check();
    }
    fn invalidate_check(&mut self) {
        self.revision = next_revision();
    }
    pub(super) fn is_empty(&self) -> bool {
        self.setup.members.is_empty()
    }
    fn replaced_member(&self, result: &Replaced) -> Option<usize> {
        self.setup
            .members
            .iter()
            .position(|member| member.id.0 == result.member.0 && member.creature == result.after)
    }
    pub(super) fn member_ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.setup.members.iter().map(|member| member.id.0)
    }
    fn unchanged_member(&self, member: &MemberDraft) -> Option<usize> {
        self.setup
            .members
            .iter()
            .position(|row| row.id.0 == member.id.0 && row == member)
    }
    pub(super) fn undo_member_result(
        &mut self,
        undo: &MemberUndo,
        absent: usize,
    ) -> Result<(), ()> {
        if !undo.holds(self) {
            return Err(());
        }
        self.members_saved = None;
        self.touch();
        match undo {
            MemberUndo::Added { member, whole, .. } => {
                let at = self.unchanged_member(member).ok_or(())?;
                if *whole || member.count == 1 {
                    self.setup.members.remove(at);
                } else {
                    self.setup.members[at].count -= 1;
                }
            }
            MemberUndo::Moved { member, place, .. } => {
                let at = self.unchanged_member(member).ok_or(())?;
                let row = self.setup.members.remove(at);
                place.restore(&mut self.setup.members, row, |row| &row.id.0);
            }
            MemberUndo::Replaced(result) => {
                if let Some(at) = self.replaced_member(result) {
                    self.setup.members[at].creature = result.before.clone();
                }
            }
            MemberUndo::Removed { index, member, .. } => {
                self.setup.members.insert(
                    (index - absent).min(self.setup.members.len()),
                    member.clone(),
                );
            }
        }
        Ok(())
    }
    fn reread_lines(&mut self) {
        self.members_saved = None;
        self.member_lines =
            splat::content::list_formats::group_member_lines(&self.source, &self.flags);
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }
    pub(super) fn linkable_name(&self) -> Option<&str> {
        self.setup.encounter.is_none().then(|| self.name.trim())
    }
    pub(super) fn belongs_to(&self, encounter: Uuid) -> bool {
        self.setup
            .encounter
            .as_ref()
            .is_some_and(|reference| reference.id == Some(encounter))
    }
    pub(super) fn origin(&self) -> design::save_row::DraftOrigin {
        self.origin
    }
    fn notes_saved(&self) -> bool {
        self.notes.same_as(
            self.saved_notes.revision(),
            &self.saved_notes,
            &self.same_notes,
        )
    }

    pub(super) fn uses_creature(&self, id: Uuid) -> bool {
        self.setup
            .members
            .iter()
            .any(|member| member.creature.id == Some(id))
    }

    pub(super) fn links_to(&self, target: &crate::world::creation::Target) -> bool {
        self.dirty()
            && (self.uses_creature(target.id) || target.linked(&self.path, self.notes.as_str()))
    }

    pub(super) fn dirty(&self) -> bool {
        self.baseline.is_none()
            || self.name != self.saved_name
            || self.setup != self.saved_setup
            || !self.notes_saved()
            || self.baseline.as_deref() != Some(self.source.as_str())
    }
    fn text(&self) -> Result<String, String> {
        let prose = (!self.notes_saved()).then(|| self.notes.as_str());
        self.recovery.draft_text(
            &self.source,
            prose,
            &self.name,
            "splat_encounter_group",
            &self.setup,
        )
    }
    fn write_text(&self, snapshot: &Snapshot) -> Result<String, String> {
        super::disk::write_text(self.text()?, snapshot)
    }

    pub(super) fn add_result(
        &mut self,
        id: Uuid,
        name: &str,
        npc_stat: Option<Uuid>,
        how: AddAs<'_>,
    ) {
        self.drop_refusal = None;
        match npc_stat {
            Some(stat) => self.add_named(stat, name.to_owned()),
            None => self.add_as(id, how),
        }
        self.member_new.push(MemberUndo::Added {
            whole: false,
            member: self.setup.members.last().expect("added member").clone(),
            name: name.to_owned(),
        });
    }

    pub(super) fn add(&mut self, id: Uuid) {
        self.add_as(id, AddAs::More(None));
    }

    fn add_as(&mut self, id: Uuid, how: AddAs<'_>) {
        self.touch();
        self.members_saved = None;
        if let Some(member) = self.setup.members.last_mut()
            && member.rejected.is_empty()
            && let Some(count) = how.combined_count(
                id,
                &member.creature,
                member.count,
                &member.overrides,
                &member.extra,
            )
        {
            member.count = count;
            self.reveal_added = Some(member_key(member));
            return;
        }
        self.setup.members.push(MemberDraft {
            id: MemberId::default(),
            rejected: Default::default(),
            extra: Mapping::new(),
            creature: EntryRef::id(id),
            count: 1,
            overrides: Mapping::new(),
        });
        self.reveal_added = self.setup.members.last().map(member_key);
    }
    pub(super) fn check_delete(
        &self,
        campaign: &Campaign,
        files: &super::disk::Files<'_>,
    ) -> Result<(), String> {
        let Some(baseline) = &self.baseline else {
            return Ok(());
        };
        if splat::content::file_id(baseline).whole() != Some(self.id) {
            return Err(format!("Check {} before deleting this group.", self.path));
        }
        if let Some(other) = files.other_paths(self.id, &self.path).next() {
            return Err(format!(
                "{other} uses the identity of {}. Reload before deleting it.",
                self.name
            ));
        }
        let path = note_path(&campaign.path, &self.path)?;
        if fs::read_to_string(&path).map_err(splat_content::file_fault::on_read(&path))?
            != *baseline
        {
            return Err(format!(
                "{} changed on disk. Reload before deleting it.",
                self.name
            ));
        }
        Ok(())
    }
    pub(super) fn has_file(&self) -> bool {
        self.baseline.is_some()
    }
    pub(super) fn add_named(&mut self, id: Uuid, name: String) {
        self.touch();
        self.members_saved = None;
        self.setup.members.push(MemberDraft {
            id: MemberId::default(),
            rejected: Default::default(),
            extra: Mapping::new(),
            creature: EntryRef::id(id),
            count: 1,
            overrides: Mapping::from_iter([("name".into(), name.into())]),
        });
        self.reveal_added = self.setup.members.last().map(member_key);
    }
    pub(super) fn validate(&self, snapshot: &Snapshot, saving: Option<Uuid>) -> Result<(), String> {
        self.check(snapshot, saving)
            .map_err(|refusal| refusal.text().to_owned())
    }
    pub(super) fn check(&self, snapshot: &Snapshot, saving: Option<Uuid>) -> Result<(), Refusal> {
        #[cfg(any(test, feature = "test-support"))]
        GROUP_CHECKS.with(|counts| counts.set((counts.get().0, counts.get().1 + 1)));
        let ends = |refusal: &Refusal| refusal.tone() == Tone::Error;
        let mut chosen = match self.check_group(snapshot, saving) {
            Err(refusal) if ends(&refusal) => return Err(refusal),
            Err(refusal) => Some(refusal),
            Ok(missing) => missing,
        };
        for member in &self.setup.members {
            let Err(refusal) = self.check_member(member, snapshot) else {
                continue;
            };
            if ends(&refusal) {
                return Err(refusal);
            }
            if chosen
                .as_ref()
                .is_none_or(|kept| refusal.diagnosis().outranks(kept.diagnosis()))
            {
                chosen = Some(refusal);
            }
        }
        chosen.map_or(Ok(()), Err)
    }

    fn check_member(&self, member: &MemberDraft, snapshot: &Snapshot) -> Result<(), Refusal> {
        let overrides = view::checked_changes(&member.overrides);
        let assessed = assess_member(
            snapshot,
            &member.creature,
            &self.setup.side,
            overrides.as_ref().map_err(String::as_str),
        );
        let base = member_base(snapshot, &member.creature);
        let shown = shown_name(&member.overrides, base.clone());
        let in_place =
            |text: String, kind: FaultKind| Refusal::in_row(text, kind, member.id.0, &shown);
        let fault = |cause: &str| member_fault(&shown, Some(&base), None, cause);
        let not_in_place = |cause: &str| Refusal::refused(fault(cause), RefusalPlace::Footer);
        if !member.rejected.is_empty() || !(1..=MAX_COUNT).contains(&member.count) {
            return Err(not_in_place(&format!(
                "count must be from 1 to {MAX_COUNT}"
            )));
        }
        assessed
            .eligible()
            .map(|_| ())
            .map_err(|issue| match issue {
                MemberIssue::Reference(_, _) if assessed.entry().is_some() => {
                    not_in_place("this creature is unavailable in campaign content")
                }
                MemberIssue::Reference(kind, cause) => in_place(fault(cause), kind),
                MemberIssue::InvalidChange(_, cause) => {
                    in_place(fault(cause), FaultKind::InvalidChange)
                }
                MemberIssue::CannotJoin(_, cause) => not_in_place(cause),
            })
    }
    fn check_group(
        &self,
        snapshot: &Snapshot,
        saving: Option<Uuid>,
    ) -> Result<Option<Refusal>, Refusal> {
        let refuse = |text: String| Err(Refusal::refused(text, RefusalPlace::Footer));
        let mut missing = None;
        let name = self.name.trim();
        if name.is_empty() {
            missing = Some(Refusal::incomplete(
                "Enter a group name.",
                RefusalPlace::Footer,
            ));
        }
        let linkable = self.setup.encounter.is_none() && !name.is_empty();
        if linkable
            && snapshot.plan_groups.iter().any(|group| {
                group.path != self.path && group.id != self.id && same_name(&group.name, name)
            })
        {
            return refuse(format!(
                "Another group is named {name}. Choose another name."
            ));
        }
        if linkable
            && snapshot
                .templates
                .iter()
                .any(|template| same_name(&template.name, name))
        {
            return refuse(format!(
                "An encounter is named {name}. Choose another name."
            ));
        }
        if self.setup.side.trim().is_empty() {
            missing.get_or_insert(Refusal::incomplete(
                "Enter a default side for this group.",
                RefusalPlace::Footer,
            ));
        }
        if self.setup.members.is_empty() {
            missing.get_or_insert(Refusal::incomplete(
                "This group is empty. Add at least one creature.",
                RefusalPlace::SaveRow,
            ));
        }
        if self
            .setup
            .encounter
            .as_ref()
            .and_then(|reference| reference.id)
            .is_some_and(|id| {
                Some(id) != saving && !snapshot.encounter_choices().any(|(known, _)| known == id)
            })
        {
            return Err(gone_encounter());
        }
        Ok(missing)
    }
    pub(super) fn checked(
        &self,
        snapshot: &Snapshot,
        campaign: &Campaign,
        saving: Option<Uuid>,
    ) -> Result<String, String> {
        self.validate(snapshot, saving)?;
        self.text_to_save(snapshot, campaign)
    }
    fn text_to_save(&self, snapshot: &Snapshot, campaign: &Campaign) -> Result<String, String> {
        let text = self.write_text(snapshot)?;
        let entry = Entry::parse(&self.path, &text)?;
        if entry.id != self.id
            || snapshot.catalogue.entries.get(&entry.id).is_some_and(|e| {
                e.owner != campaign.id || (self.baseline.is_none() && e.entry.path != self.path)
            })
        {
            return Err("Another note uses this group’s identity.".into());
        }
        Ok(text)
    }
    fn check_now(
        &self,
        campaign: &Campaign,
        modules: &[Module],
    ) -> Result<Snapshot, ActFault<Refusal>> {
        let read = FreshRead::make(campaign, modules)?;
        match self.check(&read.snapshot, None) {
            Ok(()) => Ok(read.snapshot),
            Err(refusal) => Err(ActFault::Refused {
                refusal,
                read: Box::new(read),
            }),
        }
    }
    fn save(&mut self, campaign: &Campaign, modules: &[Module]) -> Result<(), ActFault<Refusal>> {
        let snapshot = self.check_now(campaign, modules)?;
        let files = super::disk::Files::for_save(&campaign.path, &snapshot)?;
        self.prepare_path(campaign, &snapshot, &files, &Default::default())?;
        let text = self.text_to_save(&snapshot, campaign)?;
        CampaignDocument::load(campaign)?;
        self.write(campaign, &text)?;
        Ok(())
    }
    pub(super) fn prepare_path(
        &mut self,
        campaign: &Campaign,
        snapshot: &Snapshot,
        files: &super::disk::Files<'_>,
        reserved: &std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        self.invalidate_check();
        if self.has_file() {
            return self.recovery.check(
                files,
                &mut self.path,
                self.baseline.as_deref(),
                ("group", &self.name),
            );
        }
        if let Some(path) = files.claiming(self.id).first() {
            return Err(format!("{path} already uses this group’s identity."));
        }
        let folder = super::CombatFolder::Groups
            .note_directory(campaign, snapshot.saved_options.group_folder.as_str())?;
        self.path = super::named_note_path(&campaign.path, &folder, &self.name, reserved)?;
        Ok(())
    }
    pub(super) fn file_gone(&self) -> bool {
        self.recovery.file_gone()
    }
    pub(super) fn has_disk_change(&self) -> bool {
        self.recovery.change.is_some()
    }
    pub(super) fn disk_view(&self, snapshot: &Snapshot) -> Option<super::disk::DiskView> {
        self.recovery
            .view(&self.write_text(snapshot).ok()?, ("group", &self.name))
    }
    pub(super) fn accept_disk_change(&mut self) -> bool {
        let Some(change) = self.recovery.accept() else {
            return false;
        };
        self.path = change.path;
        self.baseline = change.text;
        if let Some(text) = &self.baseline {
            self.source.clone_from(text);
            self.reread_lines();
        }
        self.touch();
        true
    }
    pub(super) fn reload(
        &mut self,
        root: &std::path::Path,
        snapshot: Option<&Snapshot>,
    ) -> Result<Option<Self>, String> {
        if self.file_gone() {
            return Ok(None);
        }
        self.recovery.change = None;
        let group = Self::open(root, &self.path, snapshot)?;
        if group.id != self.id {
            return Err(format!("{} now holds a different group.", self.path));
        }
        Ok(Some(group))
    }
    fn write(&mut self, campaign: &Campaign, text: &str) -> Result<(), String> {
        let path = note_path(&campaign.path, &self.path)?;
        let folder = path.parent().ok_or("Missing group folder")?;
        fs::create_dir_all(folder).map_err(splat_content::file_fault::on_make_folder(folder))?;
        #[allow(
            clippy::disallowed_methods,
            reason = "the encounter group editor owns this draft"
        )]
        splat_content_ui::file_act::save_entry(
            &campaign.path,
            &self.path,
            self.baseline.as_deref(),
            text,
        )?;
        self.saved_text(text);
        Ok(())
    }
    pub(super) fn change(
        &self,
        campaign: &Campaign,
        text: Option<&str>,
    ) -> Result<crate::file_batch::Change, String> {
        Ok(crate::file_batch::Change::text(
            note_path(&campaign.path, &self.path)?,
            self.baseline.as_deref(),
            text,
        ))
    }
    pub(super) fn saved_text(&mut self, text: &str) {
        self.touch();
        self.recovery = Default::default();
        self.member_new.clear();
        self.drop_refusal = None;
        self.results_ended = true;
        self.source = text.to_owned();
        if let Ok(entry) = Entry::parse(&self.path, text) {
            self.flags = entry.flags.clone();
        }
        self.reread_lines();
        self.baseline = Some(text.to_owned());
        self.origin = design::save_row::DraftOrigin::Saved;
        self.saved_name = self.name.clone();
        self.saved_setup = self.setup.clone();
        let trimmed = self.notes.trim().to_owned();
        if !self.notes.same_words(&trimmed) {
            self.notes.loaded(&trimmed);
        }
        self.saved_notes = Revised::new(self.notes.as_str().to_owned());
    }
}

pub(super) fn shown_name(block: &Mapping, name: String) -> String {
    let draft = view::editing(block).ok();
    preview_name(draft.as_ref().map(|(values, _)| values), name)
}

pub(super) fn preview_name(values: Option<&Overrides>, name: String) -> String {
    values
        .and_then(|values| values.name.as_deref())
        .filter(|name| name.chars().count() <= MAX_NAME)
        .map_or(name, |changed| changed.trim().to_owned())
}

const NONE_CAN_JOIN: &str = "No members can join.";
const LINKED_CAUSE: &str = "it is a character, so it joins from the roster";
pub const NO_MAX_HP_CAUSE: &str = "it has no maximum HP. Set it with this member’s Edit button";

pub fn member_fault(shown: &str, base: Option<&str>, line: Option<usize>, cause: &str) -> String {
    let mut text = member_fault_name(shown, base);
    if let Some(line) = line {
        text.push_str(&format!(" · line\u{a0}{line}"));
    }
    format!(
        "{text}: {}.",
        splat::content::layout::cause_words(cause.trim().trim_end_matches('.'))
    )
}

fn member_fault_name(shown: &str, base: Option<&str>) -> String {
    let shown = shown.trim();
    match base.map(str::trim) {
        Some(base) if !base.is_empty() && base != shown => format!("{shown} (as {base})"),
        _ => shown.to_owned(),
    }
}

fn missing_known(snapshot: &Snapshot, reference: &EntryRef) -> bool {
    snapshot
        .known_creature_names
        .contains_key(&reference.label())
        && snapshot.catalogue.unreadable_ref(reference).is_none()
}

fn member_base(snapshot: &Snapshot, reference: &EntryRef) -> String {
    view::entry_of(snapshot, reference)
        .map(|entry| entry.name.clone())
        .or_else(|| {
            snapshot
                .known_creature_names
                .get(&reference.label())
                .cloned()
        })
        .unwrap_or_else(|| missing_member_name(None, reference.link.as_deref()))
}

fn missing_member_name(changed: Option<&str>, link: Option<&str>) -> String {
    let link = link.map(crate::sessions::plain_links).filter(|name| {
        Uuid::parse_str(name.trim()).is_err() && !splat::content::resource_key(name.trim())
    });
    changed
        .or(link.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Unknown creature")
        .to_owned()
}

fn unread_member_names(
    member: &splat::content::list_formats::UnreadGroupMember,
    catalogue: Option<&Catalogue>,
) -> (String, String) {
    let base = member
        .creature
        .clone()
        .and_then(|value| serde_yaml_ng::from_value::<EntryRef>(value).ok())
        .and_then(|reference| catalogue?.resolve_ref(&reference).ok())
        .and_then(|id| catalogue?.entries.get(&id))
        .map_or_else(
            || missing_member_name(None, Some(&member.label)),
            |entry| entry.entry.name.clone(),
        );
    let shown = if member.name.is_empty() {
        base.clone()
    } else {
        member.name.clone()
    };
    (shown, base)
}

pub(super) fn load(snapshot: &Snapshot, campaign: Uuid) -> Vec<Arc<RunGroup>> {
    let mut groups: Vec<_> = snapshot
        .catalogue
        .entries
        .values()
        .filter(|e| e.private && e.owner == campaign && e.entry.kind == "encounter_group")
        .filter_map(|e| {
            let source = snapshot.catalogue.text_of(e.entry.id);
            resolve_group(&e.entry, source.as_deref(), snapshot, campaign)
        })
        .collect();
    groups.sort_by_key(|group| group.name.to_lowercase());
    groups
}

#[derive(Default)]
pub(super) struct GroupList {
    by_id: std::collections::HashMap<Uuid, (usize, Option<Print>)>,
    rows: Arc<Vec<Arc<RunGroup>>>,
    for_any: Vec<usize>,
    by_encounter: std::collections::HashMap<Uuid, Vec<usize>>,
    orphans: Vec<usize>,
}

impl GroupList {
    pub fn new(rows: Vec<Arc<RunGroup>>, catalogue: &Catalogue) -> Self {
        splat_session_records::walks::walked(rows.len());
        let mut list = Self::default();
        for (at, group) in rows.iter().enumerate() {
            let print = catalogue
                .text_of(group.id)
                .map(|text| Print::of(text.as_bytes()));
            list.by_id.insert(group.id, (at, print));
            match group.encounter {
                None => list.for_any.push(at),
                Some(encounter) => {
                    list.by_encounter.entry(encounter).or_default().push(at);
                    if group.encounter_name.is_none() {
                        list.orphans.push(at);
                    }
                }
            }
        }
        list.rows = Arc::new(rows);
        list
    }

    pub(super) fn by_id(&self, id: Uuid) -> Option<&RunGroup> {
        self.rows.get(self.by_id.get(&id)?.0).map(Arc::as_ref)
    }

    pub fn shared(&self) -> &Arc<Vec<Arc<RunGroup>>> {
        &self.rows
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<RunGroup>> + '_ {
        self.rows
            .iter()
            .inspect(|_| splat_session_records::walks::walked(1))
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn for_any(&self) -> impl Iterator<Item = &Arc<RunGroup>> + '_ {
        self.at_each(&self.for_any)
    }

    pub fn for_encounter(&self, id: Uuid) -> impl Iterator<Item = &Arc<RunGroup>> + '_ {
        self.at_each(self.by_encounter.get(&id).map_or(&[][..], Vec::as_slice))
    }

    pub fn orphans(&self) -> impl Iterator<Item = &Arc<RunGroup>> + '_ {
        self.at_each(&self.orphans)
    }

    fn at_each<'a>(&'a self, positions: &'a [usize]) -> impl Iterator<Item = &'a Arc<RunGroup>> {
        positions.iter().map(|&at| {
            splat_session_records::walks::walked(1);
            &self.rows[at]
        })
    }
}

impl std::ops::Index<usize> for GroupList {
    type Output = Arc<RunGroup>;
    fn index(&self, at: usize) -> &Arc<RunGroup> {
        &self.rows[at]
    }
}

pub(super) fn plan_offer(
    groups: &[Arc<RunGroup>],
    claimed: &[Arc<RunGroup>],
) -> Vec<Arc<RunGroup>> {
    let mut at: std::collections::HashMap<Uuid, usize> = std::collections::HashMap::new();
    let mut copies: Vec<Vec<Arc<RunGroup>>> = Vec::new();
    for group in groups.iter().chain(claimed) {
        let index = *at.entry(group.id).or_insert_with(|| {
            copies.push(Vec::new());
            copies.len() - 1
        });
        copies[index].push(group.clone());
    }
    copies
        .into_iter()
        .map(crate::design::resolved::Resolved::from_matches)
        .flat_map(offered)
        .collect()
}

fn offered(resolved: crate::design::resolved::Resolved<Arc<RunGroup>>) -> Vec<Arc<RunGroup>> {
    use crate::design::resolved::Resolved;
    match resolved {
        Resolved::One(group) if group.encounter.is_none() => vec![group],
        Resolved::One(_) | Resolved::None => Vec::new(),
        Resolved::Many(files) => files,
    }
}

pub(super) fn claimed(catalogue: &Catalogue, campaign: Uuid) -> Vec<Arc<RunGroup>> {
    catalogue
        .claimed(&["encounter_group"])
        .filter(|e| e.owner == campaign)
        .map(|e| {
            let problem = catalogue.unreadable.get(&e.entry.id).map_or_else(
                || "Two files claim this group.".to_owned(),
                |note| note.word.clone(),
            );
            let group = RunGroup::empty(e.entry.id, e.entry.path.clone(), e.entry.name.clone());
            Arc::new(RunGroup {
                encounter: EncounterGroup::of(&e.entry)
                    .ok()
                    .and_then(|group| group.encounter),
                problem: Some(problem),
                ..group
            })
        })
        .collect()
}

fn resolve_group(
    entry: &Entry,
    source: Option<&str>,
    snapshot: &Snapshot,
    campaign: Uuid,
) -> Option<Arc<RunGroup>> {
    let catalogue = &snapshot.catalogue;
    let unread = splat::content::list_formats::unread_group_members(
        &format!("{}{}", "\n".repeat(entry.body_line - 1), entry.body),
        &entry.flags,
    );
    let group = match EncounterGroup::of(entry) {
        Ok(group) => group,
        Err(error)
            if !unread.is_empty() && error == "This group is empty. Add at least one creature." =>
        {
            let setup: GroupSetup =
                serde_yaml_ng::from_value(entry.fields.get("splat_encounter_group")?.clone())
                    .ok()?;
            if !setup.members.is_empty() || !setup.extra.is_empty() {
                return None;
            }
            EncounterGroup {
                side: setup.side.trim().to_owned(),
                sides: setup.sides,
                encounter: setup.encounter.and_then(|reference| reference.id),
                members: Vec::new(),
            }
        }
        Err(_) => return None,
    };
    let mut members = Vec::new();
    let mut warnings = Vec::new();
    let mut unavailable = 0_u64;
    let mut unavailable_members = Vec::new();
    let (mut xp, mut xp_unknown) = (0_u64, Vec::new());
    let lines = source.map_or_else(Vec::new, |text| {
        splat::content::list_formats::group_member_lines(text, &entry.flags)
    });
    for (index, member) in group.members.iter().enumerate() {
        let line = lines.get(index).copied();
        let assessed = assess_member(
            snapshot,
            &member_ref(&member.creature),
            &group.side,
            Ok(&member.overrides),
        );
        match assessed.eligible() {
            Ok(creature) => {
                match creature_xp(creature) {
                    Some(each) => xp = xp.saturating_add(each.saturating_mul(member.count)),
                    None => xp_unknown.push(creature.name.clone()),
                }
                members.push(GroupMember {
                    entry: Arc::new(snapshot.npc_names.run_entry(
                        catalogue,
                        creature.id,
                        member.overrides.name.as_deref(),
                    )),
                    count: member.count,
                    overrides: member.overrides.clone(),
                });
            }
            Err(issue) => {
                let (kind, cause, resolved) = match issue {
                    MemberIssue::Reference(kind, cause) => (kind, cause.to_owned(), None),
                    MemberIssue::InvalidChange(entry, error) => {
                        (FaultKind::InvalidChange, override_error(error), Some(entry))
                    }
                    MemberIssue::CannotJoin(entry, cause) => {
                        (FaultKind::CannotJoin, cause.to_owned(), Some(entry))
                    }
                };
                let changed = member.overrides.name.as_deref();
                let (shown, base, name) = if let Some(resolved) = resolved {
                    let base = &resolved.name;
                    let shown = changed.unwrap_or(base);
                    let name = if shown == base {
                        shown.to_owned()
                    } else {
                        format!("{shown} (as {base})")
                    };
                    (shown.to_owned(), Some(base.clone()), name)
                } else {
                    let link = entry.fields["splat_encounter_group"]["members"]
                        .get(index)
                        .and_then(|member| member["creature"]["link"].as_str());
                    let shown = missing_member_name(changed, link);
                    let base = link.map(|link| missing_member_name(None, Some(link)));
                    (shown.clone(), base, shown)
                };
                warnings.push(MemberFault::new(
                    kind,
                    member_fault(&shown, base.as_deref(), line, &cause),
                ));
                unavailable_members.push((index, member.count, name));
                unavailable = unavailable.saturating_add(member.count);
            }
        }
    }
    for member in unread {
        let (shown, base) = unread_member_names(&member, Some(catalogue));
        let flag = &member.flag;
        let words = match flag.cause() {
            Some(cause) => member_fault(&shown, Some(&base), Some(flag.line), cause),
            None => member_fault(&shown, Some(&base), None, &flag.message),
        };
        warnings.push(MemberFault::new(FaultKind::Unreadable, words));
        let count = member.count.unwrap_or(1);
        unavailable = unavailable.saturating_add(count);
        unavailable_members.push((member.before, count, format!("{shown} (not read)")));
    }
    let problem = members.is_empty().then(|| {
        let mut problems: Vec<String> = warnings.iter().map(|fault| fault.text.clone()).collect();
        if warnings.is_empty() {
            problems.push(NONE_CAN_JOIN.into());
        }
        problems.join("\n")
    });
    Some(Arc::new(RunGroup {
        id: entry.id,
        path: entry.path.clone(),
        name: entry.name.clone(),
        side: group.side,
        sides: group.sides,
        encounter: group.encounter,
        encounter_name: group
            .encounter
            .and_then(|id| catalogue.entries.get(&id))
            .filter(|owner| {
                owner.private && owner.owner == campaign && owner.entry.kind == "encounter"
            })
            .map(|owner| owner.entry.name.clone()),
        members,
        notes: splat::content::list_formats::prose(entry),
        xp,
        xp_unknown,
        unavailable,
        unavailable_members,
        warnings,
        problem,
    }))
}

pub(super) fn row_detail(group: &RunGroup) -> String {
    format!(
        "{}{}",
        if group.encounter.is_some() && group.encounter_name.is_none() {
            "Offered in no fight · "
        } else {
            ""
        },
        group.heading()
    )
}

#[derive(Clone, Debug)]
pub struct Shown {
    campaign: Uuid,
    path: String,
    id: Uuid,
    kind: &'static str,
    name: String,
    print: Option<Print>,
}

impl Shown {
    pub(super) fn encounter(snapshot: &Snapshot, template: &super::Template) -> Self {
        Self {
            campaign: snapshot.campaign,
            path: template.path.clone(),
            id: template.id,
            kind: "encounter",
            name: template.name.clone(),
            print: template.seen,
        }
    }

    pub(super) fn group(snapshot: &Snapshot, group: &RunGroup) -> Self {
        Self {
            campaign: snapshot.campaign,
            path: group.path.clone(),
            id: group.id,
            kind: "encounter_group",
            name: group.name.clone(),
            print: snapshot
                .groups
                .by_id
                .get(&group.id)
                .and_then(|(_, print)| *print),
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    fn print(&self, campaign: &Campaign) -> Option<Print> {
        self.print.filter(|_| self.campaign == campaign.id)
    }

    pub(super) fn matches(&self, campaign: &Campaign, text: &str) -> bool {
        self.print(campaign) == Some(Print::of(text.as_bytes()))
    }
}

pub(super) struct RemovedNote {
    pub(super) act: splat_campaign::file_batch::FileAct,
    pub(super) id: Uuid,
    group: bool,
    pub(super) name: String,
}
impl RemovedNote {
    pub(super) fn remove(campaign: &Campaign, shown: &Shown, kind: &str) -> Result<Self, String> {
        let path = note_path(&campaign.path, &shown.path)?;
        if shown.kind != kind {
            return Err(if kind == "encounter" {
                "This note is not an encounter.".to_owned()
            } else {
                "This note is not a group.".to_owned()
            });
        }
        use splat_campaign::file_batch::{Action, FileAct, Refusal};
        let print = shown
            .print(campaign)
            .ok_or_else(|| Refusal::Changed.explain(&path, Action::RemoveNote))?;
        let act = FileAct::delete_seen(&path, &print, Action::RemoveNote)?;
        Ok(Self {
            act,
            id: shown.id,
            group: kind == "encounter_group",
            name: shown.name.clone(),
        })
    }
    pub(super) fn noun(&self) -> &'static str {
        if self.group { "group" } else { "encounter" }
    }
}

impl Encounters {
    pub fn group_disk(&self) -> Option<super::disk::DiskView> {
        let snapshot = self.snapshot.as_ref()?;
        let draft = self.group_draft.as_ref()?;
        draft.recovery.view(
            &draft.write_text(snapshot).unwrap_or_default(),
            ("group", &draft.name),
        )
    }

    pub fn group_disk_choice(
        &mut self,
        ctx: &StateContext,
        campaign: &Campaign,
        modules: &[Module],
        choice: crate::design::DraftChoice,
    ) {
        let Some(draft) = self.group_draft.as_mut() else {
            return;
        };
        if choice == crate::design::DraftChoice::Keep {
            if draft.accept_disk_change() {
                self.save_group_draft(ctx, campaign, modules);
            }
        } else {
            let reopened = match draft.reload(&campaign.path, self.snapshot.as_ref()) {
                Ok(reopened) => reopened,
                Err(error) => return self.fail(error),
            };
            self.discarded_group = self.group_draft.take();
            self.stamp_kept(super::KeptResult::GroupDiscarded);
            self.group_draft = reopened;
            self.error = None;
        }
    }
}

pub(super) fn shown_detail(
    entry: &Entry,
    creature: &Creature,
    changed: Option<&Resolved>,
) -> (String, bool) {
    match changed {
        Some(values) => (
            super::creature_detail(entry, creature.member.as_ref(), changed),
            values.max_hp.is_none(),
        ),
        None => (creature.detail.clone(), creature.hp_missing),
    }
}

pub(super) fn override_error(error: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    for c in error.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_digit() || (c == '-' && number.is_empty()) {
            number.push(c);
        } else {
            if !number.is_empty() {
                out.push_str(&number.parse::<i64>().map_or_else(
                    |_| number.clone(),
                    |value| {
                        let digits = if value == 0 {
                            "0".to_owned()
                        } else {
                            design::count(value.unsigned_abs() as usize, "", "")
                        };
                        if value < 0 {
                            format!("−{digits}")
                        } else {
                            digits
                        }
                    },
                ));
                number.clear();
            }
            if c != '\0' {
                out.push(c);
            }
        }
    }
    out
}

pub(super) fn change_words(
    overrides: &Overrides,
    entry: &Entry,
    side: &str,
    missing: &[String],
) -> String {
    let count = overrides
        .rows(&Base::of(entry, side))
        .iter()
        .filter(|row| row.by_hand)
        .count();
    let mut words = Vec::new();
    if overrides.changes_creature() {
        words.push("Changed".to_owned());
    }
    if count > 0 {
        words.push(format!("{count} to add by hand"));
    }
    if overrides.loot.is_some() {
        words.push(match missing {
            [] => "Loot".to_owned(),
            [key] => format!("Loot · no table {key}"),
            keys => format!("Loot · no tables {}", keys.join(", ")),
        });
    }
    if words.is_empty() {
        "Changed".to_owned()
    } else {
        words.join(" · ")
    }
}

impl ActFault<Refusal> {
    #[cfg(test)]
    fn into_text(self) -> String {
        match self {
            Self::Failed(words) => words,
            Self::Refused { refusal, .. } => refusal.text().to_owned(),
        }
    }
}

impl Encounters {
    fn group_refusal(&mut self) -> Option<Refusal> {
        let (snapshot, draft) = (self.snapshot.as_ref()?, self.group_draft.as_ref()?);
        #[cfg(any(test, feature = "test-support"))]
        GROUP_CHECKS.with(|counts| counts.set((counts.get().0 + 1, counts.get().1)));
        let fresh = self
            .group_check
            .as_ref()
            .is_some_and(|((revision, draft_revision), _)| {
                *revision == snapshot.revision && *draft_revision == draft.revision
            });
        if !fresh {
            let refusal = draft.check(snapshot, None).err();
            self.group_check = Some(((snapshot.revision, draft.revision), refusal));
        }
        self.group_check
            .as_ref()
            .and_then(|(_, refusal)| refusal.clone())
    }

    pub(super) fn save_group_draft(
        &mut self,
        _ctx: &StateContext,
        active: &Campaign,
        modules: &[Module],
    ) {
        let Some(draft) = self.group_draft.as_mut() else {
            return;
        };
        let path = draft.path.clone();
        self.watch_refusals(path);
        let Some(draft) = self.group_draft.as_mut() else {
            return;
        };
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| draft.check(snapshot, None).is_err())
        {
            self.refuse_group_save();
            return;
        }
        let old_name = draft.baseline.as_ref().map(|_| draft.saved_name.clone());
        let was_linkable = draft.saved_setup.encounter.is_none();
        let path = draft.path.clone();
        match draft.save(active, modules) {
            Ok(()) => {
                let name = draft.name.trim().to_owned();
                let linkable = draft.setup.encounter.is_none();
                let saved_path = draft.path.clone();
                self.saved = true;
                self.error = None;
                self.message = Some("Group saved.".into());
                self.stamp_kept(super::KeptResult::Saved);

                match old_name {
                    None if self.group_in_plan && linkable => {
                        self.saved_for_plan = Some(splat_session_records::encounters::file_link(
                            &saved_path,
                            &name,
                        ))
                    }
                    Some(old)
                        if was_linkable
                            && old.trim() != name
                            && !self.name_stays_taken(&path, old.trim()) =>
                    {
                        self.renamed_group = Some((old.trim().to_owned(), name));
                    }
                    _ => {}
                }
                if self.group_in_plan && !self.has_staged() {
                    self.close_group_in_plan();
                }
            }
            Err(ActFault::Refused { read, .. }) => {
                self.take_refused_read(*read);
                self.refuse_group_save();
            }
            Err(ActFault::Failed(words)) => self.act_failed(words),
        }
    }

    fn refuse_group_save(&mut self) {
        self.start_refused = None;
        self.error = None;
    }

    fn name_stays_taken(&self, path: &str, old: &str) -> bool {
        self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot
                .templates
                .iter()
                .any(|template| same_name(&template.name, old))
                || snapshot
                    .plan_groups
                    .iter()
                    .any(|group| group.path != path && same_name(&group.name, old))
        })
    }

    fn close_group_in_plan(&mut self) {
        self.group_draft = None;
        self.group_in_plan = false;
        self.message = None;
    }

    pub(super) fn discard_group_draft(&mut self, active: &Campaign) -> bool {
        let Some(mut draft) = self.group_draft.take() else {
            return false;
        };
        self.clear_notice();
        if draft.baseline.is_some() {
            match draft.reload(&active.path, self.snapshot.as_ref()) {
                Ok(reopened) => self.group_draft = reopened,
                Err(e) => self.fail(e),
            }
        }
        self.discarded_group = Some(draft);
        self.stamp_kept(super::KeptResult::GroupDiscarded);
        self.discarded = None;
        true
    }
}

fn draft_member_summary(draft: &GroupDraft, snapshot: &Snapshot) -> String {
    draft
        .setup
        .members
        .iter()
        .map(|member| {
            let name = member_base(snapshot, &member.creature);
            format!("{} × {}", member.count, shown_name(&member.overrides, name))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn member_key(member: &MemberDraft) -> String {
    format!("member_{}", member.id.0)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static GROUP_CHECKS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

static NEXT_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    static ISSUED_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn next_revision() -> u64 {
    ISSUED_HERE.with(|issued| issued.set(issued.get() + 1));
    NEXT_REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn revisions_issued() -> u64 {
    ISSUED_HERE.get()
}

fn remove_member(draft: &mut GroupDraft, index: usize, snapshot: &Snapshot) {
    let member = draft.setup.members.remove(index);
    let base = member_base(snapshot, &member.creature);
    let name = shown_name(&member.overrides, base);
    draft.member_new.push(MemberUndo::Removed {
        index,
        member,
        name,
    });
}

fn members_heading(draft: &GroupDraft, snapshot: &Snapshot) -> String {
    let Some(mut entry) = draft
        .text()
        .ok()
        .and_then(|text| Entry::parse(&draft.path, &text).ok())
    else {
        return "XP not known".into();
    };
    splat::content::list_formats::resolve(&mut entry, snapshot.catalogue.links(), "");
    resolve_group(&entry, None, snapshot, Uuid::nil()).map_or_else(
        || "XP not known".into(),
        |group| {
            if group.unavailable_members.is_empty() {
                group.xp_label()
            } else if group.joinable_count() == 0 {
                "None can join".into()
            } else {
                format!("{} can join · {}", group.joinable_count(), group.xp_label())
            }
        },
    )
}

pub(crate) const EDIT_GROUP: &str = "Edit group";

pub(crate) const PACKAGES_LINK: &str = "Open Campaign packages";

fn save_row_diagnosis(refusal: Option<&Refusal>, empty: bool) -> design::save_row::Diagnosis<'_> {
    use design::save_row::Diagnosis;
    match refusal {
        Some(refusal) if empty && refusal.diagnosis().only_incomplete() => {
            Diagnosis::incomplete(EMPTY_REASON)
        }
        Some(refusal) => refusal.diagnosis().clone(),
        None if empty => Diagnosis::incomplete(EMPTY_REASON),
        None => Diagnosis::valid(),
    }
}

pub struct GroupView {
    pub id: Uuid,
    pub name: String,
    pub back: super::model::BackLine,
    pub save_primary: bool,
    pub save_blocked: Option<String>,
    pub state: crate::design::save_row::SaveWord,
    pub discard: bool,
    pub empty_reason: Option<&'static str>,
    pub elsewhere: Option<&'static str>,
    pub fields: GroupFields,
    pub summary: String,
    pub reading: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum MemberAct<'a> {
    Duplicate,
    Move(super::model::RowMove<view::MemberTarget>),
    Remove,
    Count(&'a Result<i64, String>),
}

pub struct GroupEdit<'a>(&'a mut GroupDraft);

impl GroupEdit<'_> {
    pub fn name(&mut self, words: &str) {
        self.0.name = words.to_owned();
        self.0.touch();
    }
    pub fn side(&mut self, side: &str) {
        if !side.trim().is_empty() {
            self.0.setup.side = side.trim().to_lowercase();
            self.0.touch();
        }
    }
    pub fn notes(&mut self, words: &str) {
        self.0.notes.loaded(words);
        self.0.touch();
    }
}

impl Encounters {
    pub fn group_frame(
        &mut self,
        sources: Option<&crate::loot_editor::Sources>,
    ) -> Option<GroupView> {
        let dirty = self.draft_dirty();
        let refusal = self.group_refusal();
        let snapshot = self.snapshot.as_ref();
        let draft = self.group_draft.as_ref()?;
        let empty = draft.setup.members.is_empty();
        let changed = if dirty {
            design::memo::Changed::Yes
        } else {
            design::memo::Changed::No
        };
        let primary = design::save_row::Primary::Draft;
        let mut state = design::DraftState::new(draft.origin(), changed, primary).locks_campaign();
        state = state.check(save_row_diagnosis(refusal.as_ref(), empty));
        if self.message.is_some() {
            state = state.just_saved();
        }
        let in_plan = self.group_in_plan;
        let head = design::EditorHead::new(design::EditorKind::Group { in_plan }, &*self);
        let (word, back_name) = head.back_words();
        let elsewhere = refusal.as_ref().and_then(|refusal| match refusal.place() {
            RefusalPlace::BelongsTo => Some(GONE_BESIDE_SAVE),
            RefusalPlace::Member(_) => Some(MEMBER_BESIDE_SAVE),
            _ => None,
        });
        let summary = snapshot.map_or_else(String::new, |snapshot| {
            draft_member_summary(draft, snapshot)
        });
        let reading = snapshot.is_none();
        let id = draft.id();
        let name = draft.name.clone();
        let fields = self.group_fields_at(view::GroupAt::Open, sources)?;
        Some(GroupView {
            id,
            name,
            back: super::model::BackLine {
                word,
                name: back_name,
                held: head.held_by().map(|draft| self.held_reason(draft)),
            },
            save_primary: matches!(state.save_weight(), design::save_row::SaveWeight::Primary),
            save_blocked: state.save_blocked().map(str::to_owned),
            state: state.word(),
            discard: state.discard_shown() || self.has_staged(),
            empty_reason: empty.then_some(EMPTY_REASON),
            elsewhere,
            fields,
            summary,
            reading,
        })
    }

    pub fn group_head_act(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        modules: &[Module],
        act: super::model::HeadAct,
    ) -> bool {
        match act {
            super::model::HeadAct::Back => {
                self.clear_notice();
                self.close_group_in_plan();
                self.error = None;
                true
            }
            super::model::HeadAct::Discard => self.discard_group_draft(active),
            _ => {
                if self.group_draft.as_ref().is_some_and(GroupDraft::dirty) {
                    self.save_group_draft(ctx, active, modules);
                }
                false
            }
        }
    }

    pub fn group_members(&self) -> Option<Vec<(String, u64)>> {
        let draft = self.group_draft.as_ref()?;
        Some(
            draft
                .setup
                .members
                .iter()
                .map(|member| (member.creature.label(), member.count))
                .collect(),
        )
    }

    pub fn group_open(&self) -> Option<bool> {
        self.group_draft.as_ref().map(GroupDraft::dirty)
    }

    pub fn edit_group(&mut self, edit: impl FnOnce(&mut GroupEdit<'_>)) {
        if let Some(draft) = self.group_draft.as_mut() {
            edit(&mut GroupEdit(draft));
        }
    }

    pub(super) fn group_lines<'f>(
        &mut self,
        messages: &mut design::outcome::Messages<'f, super::FooterPress>,
        frame: &'f design::outcome::PaneFrame,
        root: &std::path::Path,
        refusal: Option<&Refusal>,
        file_warnings: Vec<String>,
    ) {
        self.record_member_results();
        let kinds = self.kept_results(false);
        self.drop_line(super::model::Roster::Group, messages);
        self.member_lines(messages, frame, root, self.group_draft.iter());
        let id = self
            .group_draft
            .as_ref()
            .map(|draft| super::Removal(draft.id()));
        self.removal_lines(messages, frame, root, super::RemovalView::Group(id));
        for line in self.kept_lines(frame, &kinds) {
            messages.kept(line);
        }
        self.choice_line(messages, frame, root);
        for line in self.separation_lines(frame, root) {
            messages.kept(line);
        }
        let reason = match &self.error {
            Some(super::EditorMessage::Failed(words)) => {
                Some(super::EncounterFault::Failed(words.clone()))
            }
            _ => refusal.and_then(|refusal| {
                refusal.footer().map(|words| {
                    super::EncounterFault::refusal(words.to_owned(), refusal.diagnosis())
                })
            }),
        };
        if let Some(fault) = reason {
            messages.outcome(design::outcome::FaultMessage::new(&fault));
        }
        if let Some(error) = self.separation_failure() {
            messages.outcome(design::outcome::FaultMessage::new(
                &super::EncounterFault::SeparationFailed(error),
            ));
        }
        for warning in file_warnings {
            messages.outcome(design::outcome::FaultMessage::new(
                &super::EncounterFault::FileWarning(warning),
            ));
        }
    }

    pub fn group_footer(
        &mut self,
        frame: &design::outcome::PaneFrame,
        root: &std::path::Path,
    ) -> Vec<design::outcome::plain::PlainLine<super::FooterPress>> {
        let refusal = self.group_refusal();
        let file_warnings: Vec<String> = self
            .group_draft
            .as_ref()
            .map(|draft| {
                let unread =
                    splat::content::list_formats::unread_group_members(&draft.source, &draft.flags);
                draft
                    .flags
                    .iter()
                    .filter(|flag| !unread.iter().any(|member| member.flag.line == flag.line))
                    .map(|flag| flag.message.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut messages = design::outcome::Messages::new();
        self.group_lines(&mut messages, frame, root, refusal.as_ref(), file_warnings);
        messages.into_plain()
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::super::{
        Draft,
        tests::{editor_with_draft, loaded_editor},
    };
    use super::*;

    use splat_content_ui::test_support::{temp_campaign, with_document};

    fn campaign(root: &std::path::Path) -> Campaign {
        let campaign = Campaign::local(Uuid::new_v4(), "Arena", root);
        with_document(campaign)
    }
    fn with_scout() -> (tempfile::TempDir, Campaign, Uuid) {
        let (dir, campaign) = temp_campaign(campaign);
        let scout = creature(dir.path(), "Scout");
        (dir, campaign, scout)
    }

    fn creature(root: &std::path::Path, name: &str) -> Uuid {
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            root,
            &format!("{name}.md"),
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: {name}\nsplat_creature: {{cr_text: '1/4 (XP 50; PB +2)'}}\nsplat_stats:\n  max_hp: {{value: 10}}\n  armor_class: {{value: 15}}\n  initiative: {{value: 2}}\n  speed: {{value: 30}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        id
    }

    #[test]
    fn combat_folders_only_choose_destinations_for_new_notes() {
        for custom in [false, true] {
            let (dir, campaign, scout) = with_scout();
            let root = dir.path();
            let manifest = root.join("Campaign.md");
            let defaults = fs::read_to_string(&manifest).unwrap();
            let (encounters, groups, runs) = if custom {
                fs::write(&manifest, defaults.replacen("splat_schema: 2", "splat_schema: 2\nsplat_encounter_folder: Combat/Encounters\nsplat_group_folder: Combat/Groups\nsplat_run_folder: Combat/Runs", 1)).unwrap();
                ("Combat/Encounters", "Combat/Groups", "Combat/Runs")
            } else {
                ("Encounters", "Encounter Groups", "Encounter Runs")
            };
            let mut fight = Draft::new();
            fight.name = "Ambush".into();
            fight.add(scout, false);
            let mut owned = GroupDraft::for_encounter(fight.id);
            owned.name = "Relief".into();
            owned.add(scout);
            fight.groups.push(owned);
            fight.save(&campaign, &[]).unwrap();
            let mut group = GroupDraft::new();
            group.name = "Patrol".into();
            group.add(scout);
            group.save(&campaign, &[]).unwrap();
            let path = format!("{encounters}/Ambush.md");
            assert_eq!(fight.path, path, "new encounters follow Campaign.md");
            assert!(
                root.join(groups).join("Relief.md").is_file(),
                "the encounter saves its group in the group folder"
            );
            assert_eq!(
                group.path,
                format!("{groups}/Patrol.md"),
                "standalone groups follow Campaign.md"
            );
            let fight_id = fight.id;
            let mut editor = editor_with_draft(&campaign, fight);
            let mut run = editor.start_run(&campaign, &[]).unwrap();
            run.save().unwrap();
            assert!(run.path().unwrap().starts_with(root.join(runs)));
            drop(run);
            let (problems, count) = splat_campaign::folder_check::check(root).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(
                count, 6,
                "campaign, creature, encounter, two groups and run"
            );
            editor.refresh_now(&campaign, &[]);
            let campaigns = crate::campaigns::Campaigns::default();
            let snapshot = editor.snapshot.as_ref().unwrap();
            let shown = Shown::group(snapshot, snapshot.groups.by_id(group.id).unwrap());
            let encounter = Shown::encounter(
                snapshot,
                snapshot.templates.first_with_id(fight_id).unwrap(),
            );
            let file = root.join(&group.path);
            let original = fs::read_to_string(&file).unwrap();
            let new_id = Uuid::new_v4();
            let replacement = original.replace(&group.id.to_string(), &new_id.to_string());
            for (id, words) in [
                (new_id, replacement),
                (group.id, format!("{original}\nSynced words.\n")),
            ] {
                fs::write(&file, &words).unwrap();
                for refresh in [false, true] {
                    if refresh {
                        editor.refresh_now(&campaign, &[]);
                        assert!(editor.group_name(id).is_some());
                    }
                    editor.list_act(
                        super::super::ListAction::Duplicate(shown.clone()),
                        &campaign,
                        &campaigns,
                    );
                    assert_eq!(
                        editor.error_text(),
                        Some("The note changed on disk. Nothing was copied.")
                    );
                    assert!(!root.join(groups).join("Patrol copy.md").exists());
                    editor.list_act(
                        super::super::ListAction::RemoveGroup(shown.clone()),
                        &campaign,
                        &campaigns,
                    );
                    assert_eq!(
                        editor.error_text(),
                        Some("The note changed on disk. Nothing was removed.")
                    );
                    assert_eq!(fs::read_to_string(&file).unwrap(), words);
                }
            }
            fs::write(&file, original).unwrap();
            editor.refresh_now(&campaign, &[]);
            editor.duplicate(&campaign, &campaigns, &encounter);
            assert!(
                root.join(encounters).join("Ambush copy.md").is_file(),
                "duplicates use the configured folder"
            );
            let duplicate = *editor.duplicated.keys().next().unwrap();
            let copied = root.join(encounters).join("Ambush copy.md");
            let hidden = root.join("aside");
            fs::rename(&copied, &hidden).unwrap();
            splat_campaign::file_batch::fail_read(Some(&copied));
            editor.refresh_now(&campaign, &[]);
            splat_campaign::file_batch::fail_read(None);
            fs::rename(&hidden, &copied).unwrap();
            assert!(
                !editor.undo_duplicate(duplicate, Some((&campaign, &[])))
                    && editor
                        .error_text()
                        .is_some_and(|why| why.contains("Ambush copy.md"))
                    && editor.duplicated.contains_key(&duplicate),
                "a partial listing keeps Undo duplicate"
            );
            let kind = super::super::CombatFolder::Groups;
            editor.set_folder(kind, "New groups");
            editor.save_folder(kind, &campaign);
            editor.refresh_now(&campaign, &[]);
            assert!(
                editor.undo_duplicate(duplicate, Some((&campaign, &[]))),
                "saving a different folder keeps Undo for the copy"
            );
            assert!(!root.join(encounters).join("Ambush copy.md").exists());
            assert_eq!(editor.folder(kind), Some("New groups"));
            if custom {
                fs::write(&manifest, defaults).unwrap();
                let snapshot = Snapshot::load(&campaign, &[]).unwrap();
                assert!(snapshot.templates.iter().any(|t| t.path == path));
                assert!(snapshot.groups.iter().any(|g| g.path == group.path));
                group.notes.loaded("New words.");
                group.save(&campaign, &[]).unwrap();
                let mut reopened = Draft::open(root, &path).unwrap();
                reopened.name = "A different name".into();
                reopened.save(&campaign, &[]).unwrap();
                assert!(
                    fs::read_to_string(root.join(&group.path))
                        .unwrap()
                        .contains("New words.")
                );
                assert!(
                    fs::read_to_string(root.join(path))
                        .unwrap()
                        .contains("A different name")
                );
                for old in ["Encounters", "Encounter Groups", "Encounter Runs"] {
                    assert!(!root.join(old).exists(), "unwanted {old}");
                }
            }
        }
    }

    #[test]
    fn undo_discard_brings_back_the_encounter_draft_results() {
        use super::super::{DraftResult, DraftUndo, EditorOwner};
        let (dir, active) = temp_campaign(campaign);
        let wolf = creature(dir.path(), "Wolf");
        let mut saved = Draft::new();
        saved.add(wolf, false);
        saved.save(&active, &[]).unwrap();
        let mut page = editor_with_draft(&active, Draft::open(dir.path(), &saved.path).unwrap());
        let draft = page.draft.as_mut().unwrap();
        let roster = draft.setup.roster.clone();
        let mut before = roster.clone();
        before[0].initial.insert("hp".into(), 3.into());
        draft.new_results.push(DraftUndo::Replacement {
            before,
            after: roster,
            words: "1 Wolf row replaced with Wolf.".into(),
            replaced: "Wolf".into(),
        });
        let owner = EditorOwner {
            root: active.path.clone(),
            draft: draft.results_key.id(),
            kind: DraftResult::Replacement,
            slot: draft.setup.roster[0].key.clone(),
        };
        page.record_editor_results();
        assert!(
            page.editor_results.get(&owner).is_some(),
            "recorded at the act"
        );
        page.discard_draft(&active);
        page.record_editor_results();
        assert!(
            page.editor_results.get(&owner).is_some(),
            "the discarded draft keeps its result while it waits for Undo discard"
        );
        let clean = EditorOwner {
            draft: page.draft.as_ref().unwrap().results_key.id(),
            ..owner.clone()
        };
        assert!(
            page.editor_results.get(&clean).is_none(),
            "the clean draft that replaced it shows none"
        );
        page.undo_discard();
        page.record_editor_results();
        assert!(
            page.editor_results.get(&owner).is_some(),
            "Undo discard shows the result again, with its Undo"
        );
    }

    #[test]
    fn undo_discard_brings_back_the_group_member_result() {
        let (dir, active) = temp_campaign(campaign);
        let (goblin, wolf) = (creature(dir.path(), "Goblin"), creature(dir.path(), "Wolf"));
        let mut saved = GroupDraft::new();
        saved.name = "Pack".into();
        saved.add(goblin);
        saved.add(wolf);
        saved.save(&active, &[]).unwrap();
        let mut page = Encounters {
            active: Some(active.clone()),
            group_draft: Some(GroupDraft::open(dir.path(), &saved.path, None).unwrap()),
            ..Default::default()
        };
        let draft = page.group_draft.as_mut().unwrap();
        let member = draft.setup.members.remove(0);
        draft.member_new.push(MemberUndo::Removed {
            index: 0,
            member,
            name: "Goblin".into(),
        });
        draft.touch();
        let owner = super::super::MemberOwner {
            row: draft.member_new[0].row_id(),
            root: active.path.clone(),
            draft: draft.results_key(),
        };
        page.record_member_results();
        assert!(
            page.member_results.get(&owner).is_some(),
            "recorded at the act"
        );
        page.discard_group_draft(&active);
        page.record_member_results();
        assert!(
            page.member_results.get(&owner).is_some(),
            "the discarded draft keeps its result while it waits for Undo discard"
        );
        assert!(page.undo_kept(super::super::KeptResult::GroupDiscarded, None));
        page.record_member_results();
        let draft = page.group_draft.as_mut().unwrap();
        assert_eq!(draft.setup.members.len(), 1, "the member is still removed");
        assert!(
            page.member_results.get(&owner).is_some(),
            "Undo discard shows the member result again, with its Undo"
        );
        let ctx = StateContext::new();
        let campaigns = crate::campaigns::Campaigns::default();
        for _ in 0..2 {
            let draft = page.group_draft.as_mut().unwrap();
            let owner = super::super::MemberOwner {
                row: draft.setup.members[0].id.0,
                root: active.path.clone(),
                draft: draft.results_key(),
            };
            let member = draft.setup.members.remove(0);
            draft.member_new.push(MemberUndo::Removed {
                index: 0,
                member,
                name: "Wolf".into(),
            });
            draft.touch();
            page.record_member_results();
            page.discard_group_draft(&active);
            page.poll(&ctx, &campaigns);
            assert!(
                page.member_results.get(&owner).is_some(),
                "kept while Undo discard can bring its draft back"
            );
            page.group_draft.as_mut().unwrap().name = "Edited".into();
            let _ = page.kept_results(false);
            assert!(page.discarded_group.is_none(), "Undo discard expired");
            page.poll(&ctx, &campaigns);
            assert!(
                page.member_results.is_empty(),
                "its draft cannot come back: the result ends, and no entry is left behind"
            );
            let reopened = GroupDraft::open(dir.path(), &saved.path, None).unwrap();
            page.group_draft = Some(reopened);
        }

        page.snapshot = Some(Snapshot::load(&active, &[]).unwrap());
        let before = page.group_draft.as_ref().unwrap().setup.clone();
        for id in [goblin, wolf] {
            page.add_result(super::super::model::Roster::Group, id);
        }
        page.record_member_results();
        let mut tickets: Vec<_> = page
            .member_results
            .newest_first(&active.path)
            .map(|shown| shown.ticket_for_caller_test())
            .collect();
        assert_eq!(tickets.len(), 2);
        page.undo_member(tickets.pop().unwrap());
        assert_eq!(page.group_draft.as_ref().unwrap().setup.members.len(), 3);
        page.undo_member(tickets.pop().unwrap());
        assert_eq!(page.group_draft.as_ref().unwrap().setup, before);

        let group = page.group_draft.as_mut().unwrap();
        group.setup.members[0].count = 3;
        group.setup.members[0]
            .overrides
            .insert("name".into(), "Captain".into());
        let captain = group.setup.members[0].clone();
        let members = page.group_frame(None).unwrap().fields.members;
        for member in &members {
            page.member_act(member.target, MemberAct::Remove);
        }
        let first_ticket = |page: &mut Encounters| {
            page.record_member_results();
            page.member_results
                .newest_first(&active.path)
                .last()
                .unwrap()
                .ticket_for_caller_test()
        };
        let stale = first_ticket(&mut page);
        let ticket = first_ticket(&mut page);
        page.undo_member(ticket);
        assert_eq!(
            page.group_draft.as_ref().unwrap().setup.members,
            std::slice::from_ref(&captain),
            "Undo restores the captain alone with count and changes"
        );
        page.undo_member(stale);
        assert!(
            !page.member_results.is_empty(),
            "a stale ticket leaves the other member’s Undo"
        );
        let ticket = first_ticket(&mut page);
        page.undo_member(ticket);
        let group = page.group_draft.as_mut().unwrap();
        assert_eq!(
            group.setup.members[0].id.0, captain.id.0,
            "the captain keeps first place after both Undos"
        );
        let missing = EntryRef::id(Uuid::new_v4());
        group.setup.members[0].creature = missing.clone();
        group.setup.members[1].creature = EntryRef::id(Uuid::new_v4());
        page.replace_member(members[0].target, wolf);
        page.replace_member(members[1].target, goblin);
        let ticket = first_ticket(&mut page);
        page.undo_member(ticket);
        let group = page.group_draft.as_ref().unwrap();
        assert_eq!(
            (
                &group.setup.members[0].creature,
                &group.setup.members[1].creature
            ),
            (&missing, &EntryRef::id(goblin)),
            "only the captain needs repair again"
        );
    }

    #[test]
    fn a_member_keys_its_form_by_its_identity_not_its_place() {
        let mut draft = GroupDraft::new();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        draft.add(a);
        draft.add(b);
        let keys: Vec<String> = draft.setup.members.iter().map(member_key).collect();
        assert_ne!(keys[0], keys[1], "two members, two keys");
        draft.setup.members.swap(0, 1);
        assert_eq!(
            member_key(&draft.setup.members[1]),
            keys[0],
            "A keeps its key"
        );
        assert_eq!(
            member_key(&draft.setup.members[0]),
            keys[1],
            "B keeps its key"
        );
        let read: GroupSetup =
            serde_yaml_ng::from_value(serde_yaml_ng::to_value(&draft.setup).unwrap()).unwrap();
        assert_eq!(read, draft.setup);
        assert_ne!(
            member_key(&read.members[0]),
            keys[1],
            "a member read again is new"
        );
    }

    #[test]
    fn a_group_edit_rechecks_the_last_validation_failure() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Scout");
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let mut group = GroupDraft::new();
        group.add(id);
        group.name.clear();
        let mut encounters = Encounters {
            snapshot: Some(snapshot),
            group_draft: Some(group),
            ..Default::default()
        };
        let footer = |encounters: &mut Encounters| -> Vec<String> {
            encounters
                .group_footer(&crate::design::outcome::PaneFrame::new(), dir.path())
                .into_iter()
                .map(|line| line.words)
                .collect()
        };
        let ctx = StateContext::new();
        encounters.save_group_draft(&ctx, &active, &[]);
        assert_eq!(footer(&mut encounters), ["Enter a group name."]);
        encounters.edit_group(|group| group.name("Scouts"));
        assert_eq!(footer(&mut encounters), Vec::<String>::new());
        encounters.edit_group(|group| group.name(""));
        assert_eq!(footer(&mut encounters), ["Enter a group name."]);
        encounters.edit_group(|group| group.name("Scouts"));
        let first = encounters.group_frame(None).unwrap().fields.members[0].target;
        encounters.member_act(first, MemberAct::Duplicate);
        let second = encounters.group_frame(None).unwrap().fields.members[1].target;
        encounters.member_act(first, MemberAct::Move(super::super::model::RowMove::Down));
        encounters.member_act(first, MemberAct::Count(&Ok(3)));
        let rows = encounters.group_frame(None).unwrap().fields.members;
        assert_eq!((rows[0].count, rows[1].count), (1, 3));
        encounters.member_act(first, MemberAct::Remove);
        encounters.member_act(first, MemberAct::Count(&Ok(4)));
        assert_eq!(encounters.group_members().unwrap()[0].1, 1);
        encounters.member_act(second, MemberAct::Remove);
        assert!(encounters.group_members().unwrap().is_empty());
        assert_eq!(footer(&mut encounters), Vec::<String>::new());
    }

    #[test]
    fn removing_a_saved_group_can_restore_it_without_overwriting_a_new_note() {
        let (dir, active) = temp_campaign(campaign);
        let id = creature(dir.path(), "Scout");
        let mut group = GroupDraft::new();
        group.add(id);
        group.save(&active, &[]).unwrap();
        let path = note_path(dir.path(), &group.path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let group_shown = Shown::group(&snapshot, snapshot.groups.by_id(group.id).unwrap());
        assert!(RemovedNote::remove(&active, &group_shown, "encounter").is_err());
        assert!(path.exists());
        let synced = text.replace("Scout", "Scout and a synced line");
        fs::write(&path, &synced).unwrap();
        assert_eq!(
            RemovedNote::remove(&active, &group_shown, "encounter_group").err(),
            Some("The note changed on disk. Nothing was removed.".to_owned())
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), synced);
        fs::write(&path, &text).unwrap();
        let removed = RemovedNote::remove(&active, &group_shown, "encounter_group").unwrap();
        assert!(!path.exists());
        removed.act.undo().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        fs::write(&path, "A new note").unwrap();
        assert!(removed.act.undo().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "A new note");

        let mut fight = Draft::new();
        fight.name = "Fight with Scout".into();
        fight.add(id, false);
        fight.save(&active, &[]).unwrap();
        let fight_path = note_path(dir.path(), &fight.path).unwrap();
        let fight_text = fs::read_to_string(&fight_path).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let fight_shown = Shown::encounter(
            &snapshot,
            snapshot.templates.first_with_id(fight.id).unwrap(),
        );
        assert!(RemovedNote::remove(&active, &fight_shown, "encounter_group").is_err());
        let removed = RemovedNote::remove(&active, &fight_shown, "encounter").unwrap();
        assert_eq!(removed.name, "Fight with Scout");
        assert!(!fight_path.exists());
        removed.act.undo().unwrap();
        assert_eq!(fs::read_to_string(&fight_path).unwrap(), fight_text);
    }

    #[test]
    fn a_group_saved_from_the_plan_goes_back_to_it_and_a_rename_follows() {
        let (_dir, campaign, scout) = with_scout();
        let ctx = StateContext::new();
        let mut encounters = Encounters::default();
        encounters.new_group_in_plan();
        assert!(encounters.group_open_in_plan());
        let draft = encounters.group_draft.as_mut().unwrap();
        draft.name = "Ash Pack".into();
        draft.add(scout);
        let key = member_key(&draft.setup.members[0]);
        draft.notes.loaded("They join at dawn.");
        encounters.active = Some(campaign.clone());
        encounters.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        encounters.recover(&mut drafts, |_, _| Default::default());
        drafts.restart();
        let mut encounters = Encounters {
            active: Some(campaign.clone()),
            snapshot: encounters.snapshot.take(),
            ..Default::default()
        };
        encounters.recover(&mut drafts, |_, _| Default::default());
        let restored = encounters.group_draft.as_ref().unwrap();
        assert_eq!(restored.notes.as_str(), "They join at dawn.");
        assert_eq!(member_key(&restored.setup.members[0]), key);
        assert!(encounters.group_open_in_plan());
        assert!(encounters.saved_for_plan.is_none());
        encounters.save_group_draft(&ctx, &campaign, &[]);
        encounters.recover(&mut drafts, |_, _| Default::default());
        assert!(drafts.is_empty());
        let path = "Encounter Groups/Ash Pack.md".to_owned();
        assert_eq!(
            encounters.saved_for_plan.take(),
            Some(Ok("[[Encounter Groups/Ash Pack|Ash Pack]]".into()))
        );
        assert!(encounters.group_draft.is_none());

        assert_eq!(
            encounters.open_group_in_plan(&path, &campaign),
            crate::encounters::PlanOpen::Opened
        );
        encounters.group_draft.as_mut().unwrap().name = "Cinder Pack".into();
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert_eq!(encounters.saved_for_plan, None, "it is linked already");
        assert_eq!(
            encounters.renamed_group.take(),
            Some(("Ash Pack".to_owned(), "Cinder Pack".to_owned()))
        );
        assert!(!encounters.group_open_in_plan());
    }

    #[test]
    fn a_different_group_clears_search_but_the_same_group_keeps_it() {
        let (_dir, campaign, scout) = with_scout();
        let ctx = StateContext::new();
        let mut encounters = Encounters::default();
        let mut paths = Vec::new();
        for name in ["Ash Pack", "Rival Team"] {
            encounters.new_group_in_plan();
            let draft = encounters.group_draft.as_mut().unwrap();
            draft.name = name.into();
            draft.add(scout);
            encounters.save_group_draft(&ctx, &campaign, &[]);
            paths.push(format!("Encounter Groups/{name}.md"));
        }
        assert_eq!(
            encounters.open_group_in_plan(&paths[0], &campaign),
            crate::encounters::PlanOpen::Opened
        );
        encounters.search = "wolf".into();
        assert_eq!(
            encounters.open_group_in_plan(&paths[0], &campaign),
            crate::encounters::PlanOpen::Opened
        );
        assert_eq!(encounters.search, "wolf");
        assert_eq!(
            encounters.open_group_in_plan(&paths[1], &campaign),
            crate::encounters::PlanOpen::Opened
        );
        assert!(encounters.search.is_empty());
        encounters.search = "scout".into();
        encounters.new_encounter();
        assert!(encounters.search.is_empty());
    }

    #[test]
    fn a_group_taken_up_on_the_encounters_page_links_nothing_but_a_rename_still_follows() {
        let (_dir, campaign, scout) = with_scout();
        let ctx = StateContext::new();
        let mut encounters = Encounters {
            group_draft: Some(GroupDraft::new()),
            ..Encounters::default()
        };
        let draft = encounters.group_draft.as_mut().unwrap();
        draft.name = "Ash Pack".into();
        draft.add(scout);
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert_eq!(encounters.saved_for_plan, None);
        assert!(encounters.group_draft.is_some(), "this page keeps it open");
        encounters.group_draft.as_mut().unwrap().name = "Cinder Pack".into();
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert_eq!(
            encounters.renamed_group.take(),
            Some(("Ash Pack".to_owned(), "Cinder Pack".to_owned()))
        );
    }

    #[test]
    fn a_rename_leaves_links_that_may_mean_something_else_with_the_old_name() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = GroupDraft::new();
        draft.name = "Patrol".into();
        draft.add(scout);
        draft.save(&campaign, &[]).unwrap();
        encounter_at(dir.path(), "Patrol encounter.md", "Patrol");
        let ctx = StateContext::new();
        let mut encounters = Encounters {
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            group_draft: Some(GroupDraft::open(dir.path(), &draft.path, None).unwrap()),
            ..Encounters::default()
        };
        encounters.group_draft.as_mut().unwrap().name = "Scouts".into();
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert_eq!(encounters.error, None);
        assert_eq!(encounters.renamed_group, None, "the fight keeps its links");
    }

    #[test]
    fn one_name_means_one_thing_to_a_plan() {
        let (dir, campaign, scout) = with_scout();
        let mut first = GroupDraft::new();
        first.name = "Patrol".into();
        first.add(scout);
        first.save(&campaign, &[]).unwrap();
        let mut second = GroupDraft::new();
        second.name = " PATROL ".into();
        second.add(scout);
        let error = second.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("Another group"), "{error}");
        assert!(!dir.path().join(&second.path).exists());
        first.notes.loaded("New words.");
        first.save(&campaign, &[]).unwrap();
        encounter(dir.path(), "Ford");
        second.name = "ford".into();
        let error = second.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("An encounter"), "{error}");
    }

    #[test]
    fn groups_of_different_encounters_can_share_a_name_and_a_plan_offers_neither() {
        let (dir, campaign, scout) = with_scout();
        let (bridge, shrine) = (
            encounter(dir.path(), "Bridge"),
            encounter(dir.path(), "Shrine"),
        );
        let mut drafts = [
            GroupDraft::for_encounter(bridge),
            GroupDraft::for_encounter(shrine),
            GroupDraft::new(),
        ];
        for draft in &mut drafts {
            draft.name = "Reinforcements".into();
            draft.add(scout);
            draft.save(&campaign, &[]).unwrap();
        }
        let [_, _, mut free] = drafts;
        let mut encounters = Encounters {
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Encounters::default()
        };
        let offered = encounters.plan_groups();
        assert!(matches!(offered.as_slice(), [group] if group.encounter.is_none()));
        let _ = encounters.plan_kept();
        let _ = encounters.plan_kept();
        assert_eq!(
            encounters.plan_kept_builds, 1,
            "a quiet frame copies no plan list"
        );
        free.name = "Wolf Pack".into();
        free.save(&campaign, &[]).unwrap();
        encounters.snapshot = Some(Snapshot::load(&campaign, &[]).unwrap());
        let kept = encounters.plan_kept();
        assert_eq!(
            kept.groups
                .iter()
                .map(|group| group.name.as_str())
                .collect::<Vec<_>>(),
            ["Wolf Pack"],
            "a group renamed on disk is listed by its new name"
        );
        let run = crate::encounter_run::SavedRunInfo {
            id: Some(Uuid::new_v4()),
            source: bridge,
            label: "Round 2".into(),
            round: 2,
            ..crate::encounter_run::SavedRunInfo::fixture(
                "bridge.json",
                "Bridge",
                crate::encounter_run::Standing::Unfinished,
            )
        };
        encounters.snapshot.as_mut().unwrap().take_run_list(
            Ok(crate::encounter_run::RunFolder {
                runs: super::super::runs::Rows::new(vec![run.clone()]),
                unread: Default::default(),
            }),
            false,
        );
        encounters.note_run_facts();
        let kept = encounters.plan_kept();
        assert!(
            kept.fights
                .iter()
                .any(|fight| fight.name == "Bridge" && fight.saved.is_some()),
            "a run saved for a fight is listed with it"
        );
        let snapshot = encounters.snapshot.as_mut().unwrap();
        let mut runs = Vec::new();
        for n in 0..200 {
            let id = Uuid::new_v4();
            snapshot.templates.put(super::super::Template {
                path: format!("Fight {n}.md"),
                id,
                name: format!("Fight {n}"),
                summary: None,
                difficulty: Default::default(),
                repeatable: false,
                seen: None,
            });
            runs.push(crate::encounter_run::SavedRunInfo {
                path: format!("fight-{n}.json").into(),
                id: Some(Uuid::new_v4()),
                source: id,
                encounter: format!("Fight {n}"),
                ..run.clone()
            });
        }
        runs.reverse();
        let count = runs.len();
        snapshot.take_run_list(
            Ok(crate::encounter_run::RunFolder {
                runs: super::super::runs::Rows::new(runs),
                unread: Default::default(),
            }),
            false,
        );
        encounters.note_run_facts();
        let before = super::super::rows_walked();
        let kept = encounters.plan_kept();
        let walked = super::super::rows_walked() - before;
        assert_eq!(
            kept.fights
                .iter()
                .filter(|fight| fight.saved.is_some())
                .count(),
            count,
            "each fight lists its own run"
        );
        assert!(
            walked <= count,
            "a rebuild walks each run row at most once: {walked} for {count} rows"
        );
    }

    #[test]
    fn a_group_saved_for_an_encounter_from_the_plan_is_not_linked_there() {
        let (dir, campaign, scout) = with_scout();
        let owner = encounter(dir.path(), "Bridge");
        let ctx = StateContext::new();
        let mut encounters = Encounters::default();
        encounters.new_group_in_plan();
        let mut draft = GroupDraft::for_encounter(owner);
        draft.name = "Wave".into();
        draft.add(scout);
        encounters.group_draft = Some(draft);
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert_eq!(encounters.error, None);
        assert_eq!(encounters.saved_for_plan, None);
        assert!(!encounters.group_open_in_plan());
    }

    #[test]
    fn an_encounter_draft_left_open_does_not_hide_a_plan_groups_undo() {
        let mut encounters = Encounters::default();
        encounters.new_group_in_plan();
        encounters.draft = Some(Draft::new());
        encounters.active = Some(campaign(std::path::Path::new("arena")));
        let ticket = discard_in_plan(&mut encounters);
        assert!(encounters.group_discarded_in_plan());
        encounters.undo_group_discard_in_plan(ticket);
        assert!(encounters.group_open_in_plan());
    }

    fn discard_in_plan(encounters: &mut Encounters) -> design::results::Ticket {
        encounters.discarded_group = encounters.group_draft.take();
        encounters.stamp_kept(super::super::KeptResult::GroupDiscarded);
        discard_ticket(encounters)
    }

    fn discard_ticket(encounters: &Encounters) -> design::results::Ticket {
        let root = encounters.active.as_ref().unwrap().path.clone();
        encounters
            .kept
            .get(&super::super::KeptOwner {
                root,
                kind: super::super::KeptResult::GroupDiscarded,
            })
            .expect("the discard is in the page's store")
            .ticket_for_caller_test()
    }

    #[test]
    fn a_group_discarded_in_the_plan_can_come_back_there() {
        let mut encounters = Encounters {
            active: Some(campaign(std::path::Path::new("arena"))),
            ..Encounters::default()
        };
        encounters.new_group_in_plan();
        encounters.group_draft.as_mut().unwrap().name = "Ash Pack".into();
        let ticket = discard_in_plan(&mut encounters);
        assert!(encounters.group_discarded_in_plan());
        encounters.undo_group_discard_in_plan(ticket);
        assert!(encounters.group_open_in_plan());
        assert_eq!(encounters.group_draft.as_ref().unwrap().name, "Ash Pack");
        let first = discard_in_plan(&mut encounters);
        let first_again = discard_ticket(&encounters);
        encounters.undo_group_discard_in_plan(first);
        let second = discard_in_plan(&mut encounters);
        encounters.undo_group_discard_in_plan(first_again);
        assert!(
            encounters.group_discarded_in_plan(),
            "a press on the first discard's line leaves the second discard alone"
        );
        encounters.undo_group_discard_in_plan(second);
        assert!(encounters.group_open_in_plan());
    }

    #[test]
    fn a_group_that_cannot_save_stays_open_in_the_plan() {
        let (_dir, campaign) = temp_campaign(campaign);
        let ctx = StateContext::new();
        let mut encounters = Encounters::default();
        encounters.new_group_in_plan();
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert!(encounters.group_open_in_plan());
        assert_eq!(encounters.error_text(), None);
        assert_eq!(
            encounters
                .group_frame(None)
                .and_then(|view| view.empty_reason),
            Some(EMPTY_REASON)
        );
        assert_eq!(encounters.saved_for_plan, None);
    }

    #[test]
    fn a_run_is_offered_every_creature_but_a_linked_one() {
        let (dir, campaign) = temp_campaign(campaign);
        creature(dir.path(), "Scout");
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Hero.md",
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: Hero\nsplat_creature: {{}}\nsplat_external: {{provider: dndbeyond, character_id: '1'}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let names: Vec<_> = snapshot
            .run_creatures()
            .rows()
            .iter()
            .map(|creature| creature.entry.name.as_str())
            .collect();
        assert!(names.contains(&"Scout"), "its own");
        assert!(
            !names.contains(&"Hero"),
            "a sheet can be added once, on the roster"
        );
    }

    #[test]
    fn an_unread_changes_row_cannot_join_but_other_members_stay_usable() {
        let (dir, active, scout) = with_scout();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Broken row\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 7 | [[Scout]] | Lookout | HP lots | Keep this row |\n| 2 | [[Scout]] | | | |\n| 1 | [[Lost scout]] | Picket | | |\n",
            Uuid::new_v4()
        );
        fs::write(dir.path().join("Broken row.md"), &source).unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let group = snapshot
            .groups
            .iter()
            .find(|group| group.name == "Broken row")
            .unwrap();
        assert!(
            group.problem.is_none(),
            "the valid members can join: {:?}",
            group.problem
        );
        assert!(matches!(group.members.as_slice(), [member] if member.entry.id == scout));
        assert!(group.summary().contains("2 of 10 can join"));
        assert_eq!(
            group
                .warnings
                .iter()
                .map(|warning| warning.text.as_str())
                .collect::<Vec<_>>(),
            [
                "Picket (as Lost scout) · line\u{a0}15: Not in this campaign’s packages.",
                "Lookout (as Scout) · line\u{a0}13: The change “HP lots” was not read.",
            ]
        );
        assert_eq!(group.xp_label(), "XP 100");
        let draft = GroupDraft::open(dir.path(), "Broken row.md", Some(&snapshot)).unwrap();
        let unread =
            splat::content::list_formats::unread_group_members(&draft.source, &draft.flags);
        assert_eq!(
            unread
                .iter()
                .map(|row| (row.flag.message.as_str(), row.before, row.count))
                .collect::<Vec<_>>(),
            [(
                "Line 13: The change “HP lots” was not read. Use a number, such as HP +5.",
                0,
                Some(7)
            )],
            "the editor keeps the example, position and count of the rejected row"
        );
        use splat::content::layout::{Flag, FlagKind};
        let mut flags = draft.flags.clone();
        for flag in &mut flags {
            flag.message = "Other words".into();
        }
        flags.push(Flag::of(
            FlagKind::CreatureNotFound,
            14,
            "Other words".into(),
        ));
        let unread = splat::content::list_formats::unread_group_members(&draft.source, &flags);
        assert_eq!(
            unread.iter().map(|m| m.count).collect::<Vec<_>>(),
            [Some(7)]
        );
        flags.pop();
        flags.push(Flag::new(
            14,
            "Creature [[Scout]] not found or ambiguous".into(),
        ));
        let unread = splat::content::list_formats::unread_group_members(&draft.source, &flags);
        assert_eq!(
            unread.iter().map(|m| m.count).collect::<Vec<_>>(),
            [Some(7), Some(2)]
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("Broken row.md")).unwrap(),
            source
        );
        fs::write(
            dir.path().join("Broken row.md"),
            source
                .replace("| 2 | [[Scout]] | | | |\n", "")
                .replace("| 1 | [[Lost scout]] | Picket | | |\n", ""),
        )
        .unwrap();
        let snapshot = Snapshot::load(&active, &[]).unwrap();
        let group = snapshot
            .groups
            .iter()
            .find(|group| group.name == "Broken row")
            .expect("a group with only unread members stays visible");
        assert!(
            group.summary().ends_with("0 of 7 can join"),
            "{}",
            group.summary()
        );
        assert!(!group.summary().contains("XP") && !group.summary().contains("Will add"));
        assert!(group.problem.is_some());
    }

    #[test]
    fn a_group_saves_reopens_and_keeps_its_notes_and_order() {
        let (dir, campaign, scout) = with_scout();
        let guard = creature(dir.path(), "Guard");
        let mut draft = GroupDraft::new();
        draft.name = "Rival team".into();
        draft.setup.side = "rivals".into();
        draft.notes.loaded("They hold the east gate.");
        draft.add(scout);
        draft.add(scout);
        draft.add(guard);
        assert_eq!(draft.setup.members[0].count, 2, "one more of the same");
        draft.setup.members[1].overrides.insert(
            "max_hp".into(),
            serde_yaml_ng::from_str("{add: 10}").unwrap(),
        );
        draft.save(&campaign, &[]).unwrap();
        assert!(!draft.dirty());
        let reopened = GroupDraft::open(dir.path(), &draft.path, None).unwrap();
        assert_eq!(reopened.setup, draft.setup);
        assert_eq!(reopened.notes.as_str(), "They hold the east gate.");
        assert_eq!(reopened.name, "Rival team");
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let group = &snapshot.groups[0];
        assert!(group.problem.is_none(), "{:?}", group.problem);
        assert_eq!(group.xp, 150, "XP counts each creature, once for each");
        assert!(group.xp_unknown.is_empty());
        assert_eq!(group.side, "rivals");

        draft.setup.sides.set("rivals", false);
        draft.setup.members[1]
            .overrides
            .insert("side".into(), "watch".into());
        draft.save(&campaign, &[]).unwrap();
        let mut page = loaded_editor(&campaign, Draft::new());
        let matches = page.find_groups("Rival team").unwrap();
        page.add_saved_group(&matches, 0);
        let xp = |page: &Encounters| {
            let snapshot = page.snapshot.as_ref().unwrap();
            super::super::roster_difficulty(
                &page.draft.as_ref().unwrap().setup,
                &snapshot.catalogue,
                &snapshot.known_creature_names,
                &snapshot.scale,
                None,
            )
            .xp
        };
        assert_eq!(xp(&page), 50, "only the watch fights the party");
        use super::super::model::RosterAct;
        let added = page
            .draft
            .as_mut()
            .unwrap()
            .take_new_results()
            .pop()
            .expect("the batch has Undo");
        let original = page.roster_slots()[0].0.clone();
        page.roster_act(&original, RosterAct::Duplicate);
        let copy = page.roster_slots()[1].0.clone();
        page.roster_act(&copy, RosterAct::Move(super::super::model::RowMove::Up));
        page.roster_act(&copy, RosterAct::Remove);
        page.roster_act(&copy, RosterAct::Remove);
        assert_eq!(page.roster_slots()[0].0, original);
        let encounter = page.draft.as_mut().unwrap();
        let removed = encounter.take_new_results().pop().unwrap();
        assert!(added.holds(encounter));
        encounter.undo_result(&added);
        assert!(encounter.setup.roster.is_empty());
        assert!(!encounter.setup.sides.contains_key("rivals"));
        encounter.undo_result(&removed);
        assert_eq!(
            page.hostility(None, "rivals"),
            Some(false),
            "the restored row kept its side"
        );
        page.draft = Some(Draft::new());
        page.add_saved_group(&matches, 0);
        page.add_saved_group(&matches, 0);
        let encounter = page.draft.as_mut().unwrap();
        for added in encounter.take_new_results() {
            encounter.undo_result(&added);
        }
        assert_eq!(
            encounter.setup.sides,
            Draft::new().setup.sides,
            "Undo both Adds in order"
        );
        page.add_saved_group(&matches, 0);
        let preview = |page: &Encounters| matches.row(0, page).unwrap().1;
        assert!(
            preview(&page).ends_with("After Add: XP 100"),
            "matching sides keep the watch alone hostile: {}",
            preview(&page)
        );
        page.set_hostility(None, "rivals", true);
        assert!(
            preview(&page).contains("After Add: XP 300"),
            "the preview counts the hostile rivals: {}",
            preview(&page)
        );
        assert!(
            preview(&page).contains("Rivals are hostile to the party"),
            "the warning names the side that changes"
        );
        page.add_saved_group(&matches, 0);
        assert_eq!(xp(&page), 300, "the encounter decides for both copies");
        page.copy_group_for_later(&matches, 0);
        assert_eq!(
            page.hostility(Some(view::GroupAt::Owned(0)), "rivals"),
            Some(false)
        );

        page.draft = Some(Draft::new());
        page.add_saved_group(&matches, 0);
        page.add_separate_row(super::super::model::Roster::Encounter, guard);
        page.add_saved_group(&matches, 0);
        let rest = page.roster_slots()[2..].to_vec();
        let lines = page.editor_footer(&design::outcome::PaneFrame::new(), &campaign.path);
        let labels: Vec<_> = lines
            .iter()
            .filter_map(|line| line.undo.as_ref())
            .filter(|undo| undo.label.contains("Rival team"))
            .map(|undo| undo.label.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "Undo add Rival team to the roster rows 4, 5",
                "Undo add Rival team to the roster rows 1, 2"
            ],
            "both batches name their own rows"
        );
        let ticket = page
            .editor_results
            .newest_first(&campaign.path)
            .last()
            .unwrap()
            .ticket_for_caller_test();
        page.undo_editor(ticket);
        assert_eq!(page.roster_slots(), rest, "the Guard and second batch stay");
    }

    #[test]
    fn an_edit_keeps_what_the_editor_does_not_change() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = GroupDraft::new();
        draft.notes.loaded("First words.");
        draft.add(scout);
        draft.save(&campaign, &[]).unwrap();
        let path = dir.path().join(&draft.path);
        let saved = fs::read_to_string(&path).unwrap();
        let external = saved.replace("First words.", "First words.\n\n## Kept\nBy hand.");
        fs::write(&path, &external).unwrap();
        let mut draft = GroupDraft::open(dir.path(), &draft.path, None).unwrap();
        draft.name = "Renamed".into();
        draft.save(&campaign, &[]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("## Kept\nBy hand."), "{text}");
        draft.notes.loaded("Other words.");
        draft.save(&campaign, &[]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("Other words.") && !text.contains("Kept"),
            "{text}"
        );
        assert_eq!(
            GroupDraft::open(dir.path(), &draft.path, None)
                .unwrap()
                .name,
            "Renamed"
        );
    }

    #[test]
    fn an_empty_group_or_a_missing_creature_cannot_be_saved() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut draft = GroupDraft::new();
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("empty"), "{error}");
        draft.add(Uuid::new_v4());
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert_eq!(error, "Unknown creature: Not in this campaign’s packages.");
        assert!(!dir.path().join(&draft.path).exists());

        use design::save_row::{Changed, DraftState, InvalidCause, Primary, SaveWord};
        let word = |draft: &GroupDraft, refusal: &Refusal| {
            DraftState::new(draft.origin(), Changed::Yes, Primary::Draft)
                .check(save_row_diagnosis(Some(refusal), draft.is_empty()))
                .word()
        };
        let scout = creature(dir.path(), "Scout");
        let mut other = GroupDraft::new();
        other.name = "Ash Pack".into();
        other.add(scout);
        other.save(&campaign, &[]).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        draft.name.clear();
        let mut taken = GroupDraft::new();
        taken.name = "Ash Pack".into();
        let mut fresh = GroupDraft::new();
        fresh.name = "Ember Pack".into();
        for (group, text, expected) in [
            (
                draft,
                "Unknown creature: Not in this campaign’s packages.",
                SaveWord::Invalid(InvalidCause::Missing),
            ),
            (
                taken,
                "Another group is named Ash Pack. Choose another name.",
                SaveWord::Invalid(InvalidCause::Refused),
            ),
        ] {
            let refusal = group.check(&snapshot, None).unwrap_err();
            assert_eq!(refusal.text(), text);
            assert_eq!(word(&group, &refusal), expected);
        }
        let refusal = fresh.check(&snapshot, None).unwrap_err();
        assert_eq!(word(&fresh, &refusal), SaveWord::New);

        let encounter = Uuid::new_v4();
        let found =
            |groups: &[GroupDraft]| super::super::owned_groups_found(groups, &snapshot, encounter);
        let encounter_word = |groups: &[GroupDraft]| {
            let groups = found(groups);
            DraftState::new(groups.origin.unwrap(), Changed::Yes, Primary::Draft)
                .check(groups.found)
                .word()
        };
        let group_with = |name: &str, count| {
            let mut group = GroupDraft::new();
            group.name = name.into();
            group.add(Uuid::new_v4());
            group.setup.members[0].count = count;
            group
        };
        assert_eq!(encounter_word(std::slice::from_ref(&fresh)), SaveWord::New);
        assert_eq!(
            encounter_word(&[group_with("Picket", 1), fresh]),
            SaveWord::Invalid(InvalidCause::Missing)
        );

        let mut pair = group_with("Pair", 1);
        pair.add(Uuid::new_v4());
        pair.setup.members[1].count = 0;
        for _ in 0..2 {
            let refusal = pair.check(&snapshot, None).unwrap_err();
            assert_eq!(refusal.tone(), Tone::Error);
            assert!(refusal.text().contains("Count must be"), "{refusal:?}");
            pair.setup.members.reverse();
        }
        let mut pair = [group_with("Picket", 1), group_with("Vanguard", 0)];
        for _ in 0..2 {
            let groups = found(&pair);
            assert_eq!(groups.found.cause(), Some(InvalidCause::Refused));
            let cause = groups.cause.as_deref().expect("the group fault is named");
            assert!(cause.starts_with("Group Vanguard:"), "{cause}");
            assert!(
                matches!(&groups.footer, Some(super::super::EncounterFault::Failed(words)) if words.starts_with("Group Vanguard:")),
                "{:?}",
                groups.footer
            );
            pair.reverse();
        }

        let relative = format!("{FOLDER}/Broken.md");
        let unreadable = dir.path().join(&relative);
        fs::create_dir_all(unreadable.parent().unwrap()).unwrap();
        for bytes in [
            b"---\nsplat_kind: [encounter_group\n---\n".as_slice(),
            &[0xff, 0xfe, 0x00],
        ] {
            fs::write(&unreadable, bytes).unwrap();
            assert!(
                GroupDraft::open(dir.path(), &relative, Some(&snapshot)).is_err(),
                "{bytes:?}"
            );
        }
        fs::remove_file(&unreadable).unwrap();

        let before = revisions_issued();
        std::thread::spawn(|| {
            let mut other = GroupDraft::new();
            other.touch();
        })
        .join()
        .unwrap();
        assert_eq!(
            revisions_issued(),
            before,
            "another thread's drafts do not change it"
        );
        GroupDraft::new().touch();
        assert!(revisions_issued() > before, "this thread's do");

        let mut saved = GroupDraft::open(&campaign.path, &other.path, Some(&snapshot)).unwrap();
        fs::remove_file(dir.path().join(&saved.path)).unwrap();
        saved.baseline = None;
        let folder = dir.path().join(FOLDER);
        fs::remove_dir_all(&folder).unwrap();
        fs::write(&folder, "not a folder").unwrap();
        assert!(saved.write(&campaign, "text").is_err(), "the write fails");
        saved.setup.members.clear();
        saved.touch();
        let refusal = saved.check(&snapshot, None).unwrap_err();
        assert_eq!(
            word(&saved, &refusal),
            SaveWord::Invalid(design::save_row::InvalidCause::Incomplete)
        );
    }

    #[test]
    fn a_bad_override_names_its_member_and_saves_nothing() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = GroupDraft::new();
        draft.add(scout);
        draft.setup.members[0].overrides.insert(
            "max_hp".into(),
            serde_yaml_ng::from_str("{add: -10}").unwrap(),
        );
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.starts_with("Scout: Maximum HP"), "{error}");
        draft.setup.members[0].overrides.clear();
        draft.setup.members[0]
            .overrides
            .insert("level".into(), 3.into());
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("Unknown override level"), "{error}");
        assert!(!dir.path().join(&draft.path).exists());
    }

    #[test]
    fn iter_1_b_available_members_join_a_partly_unavailable_group() {
        let (dir, campaign, scout) = with_scout();
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Patrol\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 1 | [[Scout]] | | | |\n| 1 | [[Missing]] | Lookout | | |\n| 1 | [[Scout]] | Weak scout | HP -100 | |\n",
            Uuid::new_v4()
        );
        fs::write(dir.path().join("Patrol.md"), &source).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let group = &snapshot.groups[0];
        assert!(group.problem.is_none(), "{:?}", group.problem);
        assert!(matches!(group.members.as_slice(), [member] if member.entry.id == scout));
        assert_eq!(group.count_label(), "1 of 3 can join");
        assert!(
            group
                .warnings
                .iter()
                .any(|warning| warning.contains("Lookout"))
        );
        assert!(
            group
                .warnings
                .iter()
                .any(|warning| warning.contains("Weak scout"))
        );
        let kinds: Vec<_> = group
            .warnings
            .iter()
            .map(|warning| (warning.kind, warning.tone() == design::Tone::Error))
            .collect();
        assert_eq!(
            kinds,
            [
                (FaultKind::NotInPackages, false),
                (FaultKind::InvalidChange, true)
            ],
            "{:?}",
            group.warnings
        );

        let mut allies = (**group).clone();
        allies.members[0].overrides.side = Some("allies".into());
        assert_eq!(
            super::super::model::Preview::group(&allies).roster[0]
                .1
                .side,
            "Allies"
        );

        let mut draft = GroupDraft::open(dir.path(), "Patrol.md", Some(&snapshot)).unwrap();
        let refusal = draft.check(&snapshot, Some(draft.id)).unwrap_err();
        let invalid = draft.setup.members[2].id.0;
        assert_eq!(refusal.place(), RefusalPlace::Member(invalid));
        assert!(
            refusal
                .text()
                .starts_with("Weak scout (as Scout): Maximum HP")
        );
        assert!(draft.save(&campaign, &[]).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("Patrol.md")).unwrap(),
            source
        );

        assert_eq!(group.member_summary(), "Will add: 1 × Scout");
        assert_eq!(group.xp_label(), "XP 50");
        assert_eq!(
            members_heading(&draft, &snapshot),
            format!("1 can join · {}", group.xp_label())
        );
    }

    #[test]
    fn a_group_read_from_disk_says_why_it_cannot_be_added() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Stray.md",
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Stray\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{id: {id}}}\n", Uuid::new_v4()), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let problem = snapshot.groups[0].problem.clone().unwrap();
        assert!(!problem.contains(&id.to_string()), "{problem}");
        assert!(
            problem
                .starts_with("Unknown creature · line\u{a0}13: Not in this campaign’s packages."),
            "{problem}"
        );
        assert_eq!(snapshot.groups[0].member_summary(), "Will add: none");
        assert!(snapshot.issues.iter().any(|issue| issue.contains("Stray")));
    }

    #[test]
    fn missing_group_members_keep_display_names_without_exposing_keys() {
        for (extra, name) in [
            ("", "Unknown creature"),
            (", link: '[[missing:goblin_boss]]'", "Unknown creature"),
            (
                ", link: '[[00000000-0000-4000-8000-000000000001]]'",
                "Unknown creature",
            ),
            (
                ", link: '[[Creatures/Goblin Boss|Goblin Boss]]'",
                "Goblin Boss",
            ),
        ] {
            let (dir, campaign) = temp_campaign(campaign);
            splat_content_ui::test_support::write_note_fixture(dir.path(), "Stray.md", None, &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Stray\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{key: 'missing:goblin_boss'{extra}}}\n    count: 2\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap();
            let snapshot = Snapshot::load(&campaign, &[]).unwrap();
            let group = &snapshot.groups[0];
            let problem = group.problem.as_ref().unwrap();
            assert!(problem.contains(name), "{problem}");
            assert!(!problem.contains("missing:goblin_boss"), "{problem}");
            assert!(
                !problem.contains("00000000-0000-4000-8000-000000000001"),
                "{problem}"
            );
            assert_eq!(group.member_summary(), "Will add: none");
            assert_eq!(group.unavailable_members, vec![(0, 2, name.to_owned())]);
            assert_eq!(group.creature_count(), 2);
        }
        let (dir, campaign) = temp_campaign(campaign);
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(dir.path(), "Stray.md", None, &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Stray\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{id: {id}}}\n    overrides: {{name: Captain Varra}}\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let group = &snapshot.groups[0];
        assert!(
            group
                .problem
                .as_ref()
                .unwrap()
                .starts_with("Captain Varra · line\u{a0}13: Not in this campaign’s packages.")
        );
        assert!(!group.problem.as_ref().unwrap().contains(&id.to_string()));
        assert_eq!(group.member_summary(), "Will add: none");
        assert_eq!(
            group.unavailable_members,
            vec![(0, 1, "Captain Varra".into())]
        );
    }

    fn encounter(root: &std::path::Path, name: &str) -> Uuid {
        encounter_at(root, &format!("{name}.md"), name)
    }

    fn encounter_at(root: &std::path::Path, path: &str, name: &str) -> Uuid {
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            root,
            path,
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: encounter\nsplat_name: {name}\nsplat_encounter:\n  roster: []\n  sides: {{}}\n  assumptions: []\n  completion: {{mode: manual}}\n  limits: {{rounds: 1, resolution_events: 1}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        id
    }

    #[test]
    fn a_group_can_belong_to_an_encounter_and_go_back_to_any() {
        let (dir, campaign, scout) = with_scout();
        let arena = encounter(dir.path(), "Arena");
        let mut draft = GroupDraft::for_encounter(arena);
        draft.add(scout);
        draft.save(&campaign, &[]).unwrap();
        let text = fs::read_to_string(dir.path().join(&draft.path)).unwrap();
        assert!(text.contains(&arena.to_string()), "{text}");
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(snapshot.groups[0].encounter, Some(arena));
        assert_eq!(snapshot.groups[0].encounter_name.as_deref(), Some("Arena"));
        assert!(snapshot.issues.is_empty(), "{:?}", snapshot.issues);
        assert_eq!(snapshot.encounter_choices().next(), Some((arena, "Arena")));

        let mut reopened = GroupDraft::open(dir.path(), &draft.path, Some(&snapshot)).unwrap();
        assert_eq!(reopened.setup.encounter, Some(EntryRef::id(arena)));
        assert!(!reopened.dirty());
        reopened.setup.encounter = None;
        assert!(reopened.dirty(), "a change of owner needs saving");
        reopened.save(&campaign, &[]).unwrap();
        let text = fs::read_to_string(dir.path().join(&draft.path)).unwrap();
        assert!(
            !text.contains("encounter:"),
            "no field for any encounter: {text}"
        );
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert_eq!(snapshot.groups[0].encounter, None);
        assert_eq!(snapshot.groups[0].encounter_name, None);

        use view::{BelongsDetail, GroupAt};
        let north = encounter_at(dir.path(), "North/Ambush.md", "Ambush");
        let south = encounter_at(dir.path(), "South/Ambush.md", "Ambush");
        let mut encounters = Encounters {
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Encounters::default()
        };
        let mut draft = super::super::Draft::open(dir.path(), "Arena.md").unwrap();
        draft.name = "Ambush".into();
        for (at, open, expected) in [
            (
                GroupAt::Open,
                None,
                vec![("North/Ambush.md", north), ("South/Ambush.md", south)],
            ),
            (
                GroupAt::Owned(0),
                Some(draft),
                vec![
                    ("North/Ambush.md", north),
                    ("South/Ambush.md", south),
                    ("Arena.md", arena),
                ],
            ),
        ] {
            encounters.draft = open;
            let matches = encounters.belongs_find(at, "ambush");
            let rows = encounters.belongs_rows(at, &matches, 0..matches.len());
            assert_eq!(rows.len(), expected.len());
            for (path, id) in expected {
                let position = rows.iter().position(|row| row.id == id).expect(path);
                assert_eq!(
                    rows[position].detail,
                    Some(BelongsDetail::File(path.into()))
                );
                assert_eq!(
                    encounters.belongs_position(at, &matches, id),
                    Some(position)
                );
            }
            if matches!(at, GroupAt::Owned(_)) {
                assert_eq!(rows.last().map(|row| row.id), Some(arena));
            }
        }
        let mut new = super::super::Draft::new();
        new.name = "Ambush".into();
        let new_id = new.id;
        encounters.draft = Some(new);
        let at = GroupAt::Owned(0);
        let matches = encounters.belongs_find(at, "ambush");
        let found = encounters.belongs_rows(at, &matches, 0..matches.len());
        assert_eq!(
            found.last().map(|row| (row.id, row.detail.clone())),
            Some((new_id, Some(BelongsDetail::Unsaved)))
        );
        let ctx = StateContext::new();
        let mut open = super::super::Draft::open(dir.path(), "Arena.md").unwrap();
        open.groups = vec![
            GroupDraft::for_encounter(arena),
            GroupDraft::for_encounter(arena),
        ];
        open.groups_read = true;
        encounters.draft = Some(open);
        let mut work = Vec::new();
        for count in [5_000, 10_000] {
            let snapshot = encounters.snapshot.as_mut().unwrap();
            let mut rows = std::mem::take(&mut snapshot.templates).into_rows();
            rows.truncate(3);
            rows.extend((0..count).map(|n| super::super::Template {
                path: format!("Encounters/Fight {n}.md"),
                id: Uuid::new_v4(),
                name: format!("Fight {n}"),
                summary: None,
                difficulty: Default::default(),
                repeatable: false,
                seen: None,
            }));
            snapshot.templates = super::super::Templates::new(rows);
            let walked = || super::super::CHOICES_WALKED.with(std::cell::Cell::get);
            let start = walked();
            let cards = encounters
                .owned_groups(&ctx)
                .map_or(0, |owned| owned.cards.len());
            assert_eq!(cards, 2, "the open encounter's two groups");
            let matches = encounters.belongs_find(GroupAt::Owned(0), "fight");
            let page = encounters
                .belongs_rows(GroupAt::Owned(0), &matches, 0..8)
                .len();
            work.push((walked() - start, page));
        }
        assert_eq!(
            work,
            [(0, 8), (0, 8)],
            "a frame of the cards walks no encounters; a page reads a page: {work:?}"
        );
    }

    #[test]
    fn a_group_whose_encounter_is_gone_stays_usable_and_says_so() {
        let (dir, campaign, scout) = with_scout();
        let arena = encounter(dir.path(), "Arena");
        let mut draft = GroupDraft::for_encounter(arena);
        draft.add(scout);
        draft.save(&campaign, &[]).unwrap();
        fs::remove_file(dir.path().join("Arena.md")).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let group = &snapshot.groups[0];
        assert_eq!(
            group.encounter,
            Some(arena),
            "a run of it still offers it: {}",
            fs::read_to_string(dir.path().join(&draft.path)).unwrap()
        );
        assert_eq!(group.encounter_name, None);
        assert!(group.problem.is_none(), "{:?}", group.problem);
        assert!(
            snapshot
                .issues
                .iter()
                .any(|issue| issue.contains(&draft.name)),
            "{:?}",
            snapshot.issues
        );

        let mut reopened = GroupDraft::open(dir.path(), &draft.path, Some(&snapshot)).unwrap();
        reopened.name = "Renamed".into();
        let error = reopened.save(&campaign, &[]).unwrap_err().into_text();
        assert_eq!(error, GONE_ENCOUNTER);
        assert_eq!(
            reopened.check(&snapshot, None),
            Err(Refusal::missing(GONE_ENCOUNTER, RefusalPlace::BelongsTo))
        );
        let ctx = StateContext::new();
        let mut encounters = Encounters {
            snapshot: Some(snapshot),
            group_draft: Some(reopened.clone()),
            ..Default::default()
        };
        encounters.save_group_draft(&ctx, &campaign, &[]);
        assert!(encounters.error.is_none(), "{:?}", encounters.error);
        encounters.edit_group(|group| group.name("Renamed again"));
        let footer =
            encounters.group_footer(&crate::design::outcome::PaneFrame::new(), &campaign.path);
        assert!(footer.is_empty(), "{:?}", footer.len());
        reopened.setup.encounter = None;
        reopened.save(&campaign, &[]).unwrap();
    }

    #[test]
    fn a_link_in_the_note_stays_when_the_owner_does_not_change() {
        let (dir, campaign, scout) = with_scout();
        let arena = encounter(dir.path(), "Arena");
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Linked.md",
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: encounter_group\nsplat_name: Linked\nsplat_encounter_group:\n  side: enemies\n  encounter: {{id: {arena}, link: '[[Arena]]'}}\n  members:\n  - creature: {{id: {scout}}}\n", Uuid::new_v4()), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let mut draft = GroupDraft::open(dir.path(), "Linked.md", None).unwrap();
        draft.name = "Renamed".into();
        draft.save(&campaign, &[]).unwrap();
        let text = fs::read_to_string(dir.path().join("Linked.md")).unwrap();
        assert!(text.contains("[[Arena]]"), "{text}");
    }

    fn encounter_with_a_group(scout: Uuid) -> Draft {
        let mut draft = Draft::new();
        draft.name = "Arena".into();
        let mut group = GroupDraft::for_encounter(draft.id);
        group.name = "Rivals".into();
        group.add(scout);
        draft.groups.push(group);
        draft
    }

    #[test]
    fn opening_one_or_twenty_waves_reads_only_their_files() {
        use splat::content::{formats::READABLE_VISITS, work::folders_walked};
        use splat_session_records::walks::rows_walked;

        let (dir, campaign, scout) = with_scout();
        for name in ["One", "Twenty", "Other"] {
            encounter(dir.path(), name);
        }
        for n in 0..10_000 {
            let owner = match n {
                0 => "One",
                1..=20 => "Twenty",
                _ => "Other",
            };
            let id = Uuid::new_v4();
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter_group\nsplat_name: Wave {n}\nsplat_encounter: '[[{owner}]]'\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 1 | [[Scout]] | | | |\n"
            );
            fs::write(dir.path().join(format!("Wave {n}.md")), text).unwrap();
        }
        for n in 0..20_000 {
            fs::write(dir.path().join(format!("Note {n}.md")), "A plain note.").unwrap();
        }
        let mut page = Encounters {
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Default::default()
        };
        let snapshot = page.snapshot.as_ref().unwrap();
        assert_eq!(snapshot.groups.rows.len(), 10_000);
        assert!(
            snapshot
                .by_id
                .get()
                .is_some_and(|index| index.contains_key(&scout)),
            "loading the waves must use the shared creature index"
        );
        let mut work = Vec::new();
        for (path, waves) in [("One.md", 1), ("Twenty.md", 20)] {
            page.draft = Some(Draft::open(dir.path(), path).unwrap());
            let (folders, rows, links) = (folders_walked(), rows_walked(), READABLE_VISITS.get());
            page.editor_frame(&campaign).unwrap();
            let draft = page.draft.as_ref().unwrap();
            assert_eq!(draft.groups.len(), waves);
            for group in &draft.groups {
                assert!(group.belongs_to(draft.id));
                assert_eq!(group.setup.members[0].creature.id, Some(scout));
            }
            work.push((folders_walked() - folders, rows_walked() - rows));
            assert!(
                READABLE_VISITS.get() - links < 100 * waves,
                "reuse the link index"
            );
            let before = (folders_walked(), rows_walked(), READABLE_VISITS.get());
            for _ in 0..3 {
                page.editor_frame(&campaign).unwrap();
                assert_eq!(
                    page.owned_groups(&StateContext::new()).unwrap().count,
                    waves
                );
            }
            assert_eq!(folders_walked(), before.0, "no folder read on later frames");
            assert!(rows_walked() - before.1 <= 3 * waves);
            assert!(READABLE_VISITS.get() - before.2 < 3 * 100 * waves);
        }
        assert_eq!(work, [(0, 1), (0, 20)], "folder walks and group rows read");
    }

    #[test]
    fn broken_waves_leave_later_groups_editable() {
        let (dir, campaign, scout) = with_scout();
        let mut fight = Draft::new();
        for name in ["A", "B", "C", "D", "E", "F"] {
            let mut group = GroupDraft::for_encounter(fight.id);
            group.name = name.into();
            group.add(scout);
            fight.groups.push(group);
        }
        fight.save(&campaign, &[]).unwrap();
        let mut page = Encounters {
            active: Some(campaign.clone()),
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            draft: Some(Draft::open(dir.path(), &fight.path).unwrap()),
            ..Default::default()
        };
        let path = |i: usize| dir.path().join(fight.groups[i].path());
        let moved = dir.path().join("Moved.md");
        let first = fs::read(path(0)).unwrap();
        fs::rename(path(0), &moved).unwrap();
        fs::write(path(1), "---\nsplat_id: [broken\n---\n").unwrap();
        let replacement = fs::read(path(4)).unwrap();
        fs::write(path(2), &replacement).unwrap();
        assert!(
            GroupDraft::open(dir.path(), fight.groups[2].path(), page.snapshot.as_ref()).is_err(),
            "a stale list row cannot open a different group"
        );
        let hand = fs::read_to_string(path(3)).unwrap() + "\nBy hand.\n";
        fs::write(path(3), &hand).unwrap();
        let reassigned = fs::read_to_string(path(5))
            .unwrap()
            .replace(&fight.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(path(5), &reassigned).unwrap();
        page.editor_frame(&campaign).unwrap();
        let ctx = StateContext::new();
        let groups = page.owned_groups(&ctx).unwrap();
        assert_eq!(
            groups
                .cards
                .iter()
                .map(|card| card.name.as_str())
                .collect::<Vec<_>>(),
            ["D", "E"]
        );
        let lines = page.editor_footer(&crate::design::outcome::PaneFrame::new(), dir.path());
        for group in fight.groups[..3].iter().chain(&fight.groups[5..]) {
            assert!(
                lines.iter().any(|line| line.words.contains(group.path())),
                "name {}",
                group.path()
            );
        }
        page.owned_act(0, view::OwnedAct::Name("Ready".into()));
        page.editor_frame(&campaign).unwrap();
        page.save_draft(&ctx, &campaign, &[]);
        assert!(!page.encounter_dirty(), "{:?}", page.error);
        assert!(!path(0).exists());
        assert_eq!(fs::read(moved).unwrap(), first);
        assert_eq!(
            fs::read_to_string(path(1)).unwrap(),
            "---\nsplat_id: [broken\n---\n"
        );
        assert_eq!(fs::read(path(2)).unwrap(), replacement);
        assert_eq!(fs::read_to_string(path(5)).unwrap(), reassigned);
        let saved = fs::read_to_string(path(3)).unwrap();
        assert!(
            saved.contains("Ready") && saved.contains("By hand."),
            "{saved}"
        );
    }

    #[test]
    fn a_sync_copy_stops_deleting_a_wave_and_undo_keeps_the_other_edits() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        draft.save(&campaign, &[]).unwrap();
        let file = dir.path().join(draft.groups[0].path());
        let original = fs::read(&file).unwrap();
        draft.groups[0].notes.loaded("Arrive at night.");
        let mut page = loaded_editor(&campaign, draft);
        page.owned_act(0, view::OwnedAct::Delete);
        let copy = dir.path().join("Copy.md");
        fs::write(&copy, &original).unwrap();
        let draft = page.draft.as_mut().unwrap();
        draft.name = "Arena at night".into();
        assert!(
            draft.save(&campaign, &[]).is_err(),
            "refuse an ambiguous deletion"
        );
        let removed = draft.take_new_results().pop().unwrap();
        draft.undo_result(&removed);
        assert_eq!(draft.groups[0].notes.as_str(), "Arrive at night.");
        assert_eq!(draft.name, "Arena at night");
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(fs::read(&copy).unwrap(), original);

        fs::remove_file(copy).unwrap();
        let id = draft.groups[0].id;
        let replacement = String::from_utf8(original)
            .unwrap()
            .replace(&id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&file, &replacement).unwrap();
        let ctx = StateContext::new();
        page.save_draft(&ctx, &campaign, &[]);
        let offered = page.encounter_disk().is_some();
        page.encounter_disk_choice(&ctx, &campaign, &[], crate::design::DraftChoice::Keep);
        page.owned_act(0, view::OwnedAct::Delete);
        page.save_draft(&ctx, &campaign, &[]);
        assert_eq!(
            fs::read_to_string(&file).as_deref().ok(),
            Some(replacement.as_str()),
            "never remove the group that took this path"
        );
        assert!(page.encounter_dirty());
        assert!(!offered, "never offer to overwrite a different group");
    }

    #[test]
    fn saving_many_waves_checks_moves_and_copies_in_one_read() {
        use splat::content::work::folders_walked;
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        for n in 1..20 {
            let mut group = GroupDraft::for_encounter(draft.id);
            group.name = format!("Wave {n}");
            group.add(scout);
            draft.groups.push(group);
        }
        draft.save(&campaign, &[]).unwrap();
        let old = dir.path().join(draft.groups[0].path());
        let moved = dir.path().join("Moved.md");
        fs::rename(&old, &moved).unwrap();
        draft.groups[0].notes.loaded("First edit");
        let before = folders_walked();
        draft.save(&campaign, &[]).unwrap();
        let one = folders_walked() - before;
        assert!(!old.exists());
        assert!(fs::read_to_string(&moved).unwrap().contains("First edit"));
        for group in &mut draft.groups {
            group.notes.loaded("Second edit");
        }
        let before = folders_walked();
        draft.save(&campaign, &[]).unwrap();
        assert_eq!(folders_walked() - before, one, "no extra walk per wave");
        let copy = dir.path().join("Broken copy.md");
        let copied = format!(
            "---\nsplat_id: {}\nsplat_name: [broken\n---\n",
            draft.groups[1].id
        );
        fs::write(&copy, &copied).unwrap();
        draft.groups[0].notes.loaded("Unsent");
        draft.groups[1].notes.loaded("Keep me");
        assert!(draft.save(&campaign, &[]).is_err());
        assert_eq!(
            draft.groups[1].recovery.change.as_ref().unwrap().copies,
            ["Broken copy.md"]
        );
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let before = splat::content::formats::READABLE_VISITS.get();
        assert!(draft.groups[1].disk_view(&snapshot).is_some());
        assert!(
            splat::content::formats::READABLE_VISITS.get() - before < 20,
            "reuse the link index for comparisons"
        );
        assert_eq!(fs::read_to_string(copy).unwrap(), copied);
        assert!(!fs::read_to_string(moved).unwrap().contains("Unsent"));
        assert_eq!(draft.groups[1].notes.as_str(), "Keep me");
    }

    #[test]
    fn a_group_built_in_a_new_encounter_saves_with_it() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        assert!(draft.dirty());
        draft.save(&campaign, &[]).unwrap();
        assert!(!draft.dirty(), "the encounter and its group are both saved");

        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        assert!(snapshot.issues.is_empty(), "{:?}", snapshot.issues);
        assert_eq!(snapshot.groups[0].name, "Rivals");
        assert_eq!(snapshot.groups[0].encounter, Some(draft.id));
        assert_eq!(snapshot.groups[0].encounter_name.as_deref(), Some("Arena"));

        let mut reopened = Draft::open(dir.path(), &draft.path).unwrap();
        assert!(!reopened.groups_read);
        reopened.read_groups(dir.path(), &snapshot);
        assert_eq!(reopened.groups.len(), 1);
        assert!(!reopened.dirty());
    }

    #[test]
    fn groups_saved_together_cannot_both_take_one_name_for_any_encounter() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = Draft::new();
        let group = |name: &str| {
            let mut group = GroupDraft::new();
            group.name = name.into();
            group.add(scout);
            group
        };
        draft.groups = vec![group("Rivals"), group(" RIVALS ")];
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("needs a name of its own"), "{error}");
        assert!(!dir.path().join(&draft.path).exists(), "nothing is written");
        draft.name = "Ford".into();
        draft.groups = vec![group("ford")];
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(error.contains("needs a name of its own"), "{error}");
        draft.name = "Élan".into();
        draft.groups = vec![group("élan")];
        assert!(
            draft
                .save(&campaign, &[])
                .is_err_and(|error| error.into_text().contains("needs a name of its own")),
            "a link to Élan would name both the fight and the group"
        );
        draft.name = "Ford".into();
        let own = |name: &str| {
            let mut group = GroupDraft::for_encounter(draft.id);
            group.name = name.into();
            group.add(scout);
            group
        };
        let both = vec![own("Rivals"), own("Rivals")];
        draft.groups = both;
        draft.save(&campaign, &[]).unwrap();
        let file = dir.path().join("Campaign.md");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            text.replacen(
                "splat_schema: 2",
                "splat_schema: 2\nsplat_group_folder: Encounters",
                1,
            ),
        )
        .unwrap();
        let taken = dir.path().join("Encounters/Bridge 2.md");
        fs::write(&taken, "Keep this note.").unwrap();
        let mut fight = Draft::new();
        fight.name = "Bridge".into();
        let mut group = GroupDraft::for_encounter(fight.id);
        group.name = fight.name.clone();
        group.add(scout);
        fight.groups.push(group);
        fight
            .save(&campaign, &[])
            .expect("skip the reserved name and the existing file");
        assert_eq!(fight.groups[0].path, "Encounters/Bridge 3.md");
        assert_eq!(fs::read_to_string(taken).unwrap(), "Keep this note.");

        fs::write(
            &file,
            fs::read_to_string(&file)
                .unwrap()
                .replace("splat_group_folder: Encounters", "splat_group_folder: 42"),
        )
        .unwrap();
        let mut pending = GroupDraft::new();
        pending.name = "Relief".into();
        pending.add(scout);
        assert!(pending.save(&campaign, &[]).is_err());
        let mut editor = Encounters {
            active: Some(campaign.clone()),
            group_draft: Some(pending),
            ..Default::default()
        };
        editor.refresh_now(&campaign, &[]);
        let kind = super::super::CombatFolder::Groups;
        editor.set_folder(kind, "Combat/Groups");
        assert!(
            editor.folder_row(kind, &campaign).unwrap().state.can_save(),
            "repair with the group open"
        );
        editor.save_folder(kind, &campaign);
        editor
            .group_draft
            .as_mut()
            .unwrap()
            .save(&campaign, &[])
            .unwrap();
        assert!(dir.path().join("Combat/Groups/Relief.md").is_file());
    }

    #[test]
    fn a_group_that_cannot_be_saved_stops_the_whole_save_and_names_itself() {
        let (dir, campaign) = temp_campaign(campaign);
        let mut draft = Draft::new();
        let mut group = GroupDraft::for_encounter(draft.id);
        group.name = "Rivals".into();
        draft.groups.push(group);
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(
            error.contains("Group Rivals: This group is empty"),
            "{error}"
        );
        assert!(!dir.path().join(&draft.path).exists(), "no encounter note");
        assert!(draft.baseline.is_none());
        assert!(draft.dirty(), "the DM's work is still there");
    }

    #[test]
    fn a_change_to_a_group_alone_leaves_the_encounter_note_as_it_is() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        draft.save(&campaign, &[]).unwrap();
        let note = dir.path().join(&draft.path);
        let by_hand = format!("{}\nKept by hand.\n", fs::read_to_string(&note).unwrap());
        fs::write(&note, &by_hand).unwrap();
        let snapshot = Snapshot::load(&campaign, &[]).unwrap();
        let mut draft = Draft::open(dir.path(), &draft.path).unwrap();
        draft.read_groups(dir.path(), &snapshot);

        draft.groups[0].add(scout);
        assert!(draft.dirty(), "a group's change is the encounter draft's");
        draft.save(&campaign, &[]).unwrap();
        assert!(!draft.dirty());
        assert_eq!(fs::read_to_string(&note).unwrap(), by_hand);
        let reopened =
            GroupDraft::open(dir.path(), draft.groups[0].path(), Some(&snapshot)).unwrap();
        assert_eq!(reopened.setup.members[0].count, 2);

        let group = &draft.groups[0];
        let (owner, id) = (group.results_key(), group.id);
        let group_path = dir.path().join(group.path());
        let mut page = editor_with_draft(&campaign, draft);
        let link = "[[East gate]]";
        let base = page
            .edit_notes(owner, |body| {
                body.own_words(link, None);
                Some(body.revision())
            })
            .unwrap();
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::metadata(&group_path).unwrap().permissions();
        fs::set_permissions(&group_path, fs::Permissions::from_mode(0o000)).unwrap();
        let blocked = page.check_note_link(id, base, link);
        fs::set_permissions(&group_path, permissions).unwrap();
        assert!(
            matches!(blocked, Err(crate::world::UnmakeError::Retry(_))),
            "an unreadable group keeps Undo"
        );
        page.check_note_link(id, base, link).unwrap();
        page.draft.as_mut().unwrap().save(&campaign, &[]).unwrap();
        assert!(
            matches!(page.check_note_link(id, base, link),
                Err(crate::world::UnmakeError::Ended(reason)) if reason.contains("saved")),
            "Undo keeps a file linked in a saved group"
        );
        assert_eq!(fs::read_to_string(&note).unwrap(), by_hand);
    }

    #[test]
    fn a_group_given_to_another_owner_leaves_the_encounter_when_it_saves() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        draft.save(&campaign, &[]).unwrap();
        let path = draft.groups[0].path().to_owned();
        draft.groups[0].setup.encounter = None;
        assert_eq!(draft.groups.len(), 1, "it stays in view until it is saved");
        draft.save(&campaign, &[]).unwrap();
        assert!(draft.groups.is_empty());
        assert_eq!(
            GroupDraft::open(dir.path(), &path, None)
                .unwrap()
                .setup
                .encounter,
            None
        );
    }

    #[test]
    fn a_group_changed_on_disk_blocks_the_whole_save_and_keeps_the_draft() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        draft.save(&campaign, &[]).unwrap();
        let saved_name = draft.name.clone();
        let note = dir.path().join(draft.groups[0].path());
        let external = format!("{}\nFrom outside.\n", fs::read_to_string(&note).unwrap());
        fs::write(&note, &external).unwrap();

        draft.name = "Renamed".into();
        draft.groups[0].name = "Changed".into();
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert_eq!(
            error,
            super::super::disk::changed_on_disk("group", "Changed").to_string()
        );
        assert!(
            error.starts_with("Changed changed on disk."),
            "R10: {error}"
        );
        assert!(draft.groups[0].recovery.change.is_some());
        assert_eq!(fs::read_to_string(&note).unwrap(), external);
        assert!(draft.dirty(), "the group's change is still here to save");
        assert_eq!(
            Draft::open(dir.path(), &draft.path).unwrap().name,
            saved_name
        );

        let group = &mut draft.groups[0];
        let replacement = external.replace(&group.id.to_string(), &Uuid::new_v4().to_string());
        fs::write(&note, &replacement).unwrap();
        assert!(group.reload(dir.path(), None).is_err());
        assert_eq!(group.name, "Changed");
        assert!(!group.has_disk_change());
        fs::write(&note, &external).unwrap();

        draft.add_to = Some(draft.groups[0].path.clone());
        draft.focus_group = draft.add_to.clone();
        let moved = dir.path().join("Moved.md");
        fs::rename(&note, &moved).unwrap();
        let note = moved;
        assert!(draft.save(&campaign, &[]).is_err());
        assert_eq!(draft.groups[0].path(), "Moved.md");
        assert_eq!(draft.add_to.as_deref(), Some("Moved.md"));
        assert_eq!(draft.focus_group, draft.add_to);
        assert_eq!(fs::read_to_string(&note).unwrap(), external);

        fs::remove_file(&note).unwrap();
        draft.groups[0].recovery = Default::default();
        assert!(draft.save(&campaign, &[]).is_err());
        assert!(draft.groups[0].file_gone());
        draft.groups_read = true;
        let mut editor = loaded_editor(&campaign, draft);
        let ctx = StateContext::new();
        let view = editor.encounter_disk().expect("the gone group's conflict");
        assert_eq!(view.lose, "Remove group and lose draft");
        editor.encounter_disk_choice(&ctx, &campaign, &[], crate::design::DraftChoice::Discard);
        let draft = editor.draft.as_ref().unwrap();
        assert!(draft.groups.is_empty(), "the gone group left the draft");
        assert!(editor.error.is_none());
        editor.draft.as_mut().unwrap().name = "Renamed again".into();
        let lines = editor.editor_footer(&crate::design::outcome::PaneFrame::new(), &campaign.path);
        let removed = lines
            .iter()
            .find(|line| line.words == "Changed removed. Its draft was discarded.")
            .expect("the footer names the group and what was lost");
        assert_eq!(
            removed.undo.as_ref().map(|undo| undo.label.as_str()),
            Some("Undo remove Changed")
        );
        let undo = removed.press_undo().expect("its Undo");
        editor.footer_press(
            &ctx,
            undo,
            &campaign,
            &crate::campaigns::Campaigns::default(),
        );
        let draft = editor.draft.as_ref().unwrap();
        assert_eq!(draft.name, "Renamed again", "the unrelated edit stays");
        assert_eq!(draft.groups.len(), 1);
        assert_eq!(
            draft.groups[0].name, "Changed",
            "the group comes back with its draft"
        );
        assert!(!note.exists(), "nothing was written");
    }

    #[test]
    fn a_group_read_again_from_disk_ends_its_old_member_result() {
        let (dir, campaign, scout) = with_scout();
        let mut draft = encounter_with_a_group(scout);
        draft.save(&campaign, &[]).unwrap();
        let mut other = GroupDraft::for_encounter(draft.id);
        other.name = "Others".into();
        draft.groups.push(other);
        draft.groups_read = true;
        let note = dir.path().join(draft.groups[0].path());
        let mut page = loaded_editor(&campaign, draft);
        let ctx = StateContext::new();
        let campaigns = crate::campaigns::Campaigns::default();
        let has = |page: &Encounters, draft| {
            page.member_results
                .newest_first(&campaign.path)
                .any(|shown| shown.value().owner.draft == draft)
        };
        for round in 0..20 {
            let draft = page.draft.as_mut().unwrap();
            for group in &mut draft.groups {
                if group.setup.members.is_empty() {
                    group.add(scout);
                }
                let member = group.setup.members.remove(0);
                group.member_new.push(MemberUndo::Removed {
                    index: 0,
                    member,
                    name: "Scout".into(),
                });
                group.touch();
            }
            let (gone, kept) = (draft.groups[0].results_key(), draft.groups[1].results_key());
            page.record_member_results();
            page.poll(&ctx, &campaigns);
            assert!(has(&page, gone) && has(&page, kept), "both recorded");
            let outside = format!(
                "{}\nFrom outside, round {round}.\n",
                fs::read_to_string(&note).unwrap()
            );
            fs::write(&note, &outside).unwrap();
            let draft = page.draft.as_mut().unwrap();
            assert!(
                draft.save(&campaign, &[]).is_err(),
                "the change blocks Save"
            );
            assert_eq!(
                page.encounter_disk().map(|view| view.lose),
                Some("Use disk version".to_owned())
            );
            page.encounter_disk_choice(&ctx, &campaign, &[], crate::design::DraftChoice::Discard);
            page.poll(&ctx, &campaigns);
            let draft = page.draft.as_ref().unwrap();
            assert_ne!(
                draft.groups[0].results_key(),
                gone,
                "the group was read again"
            );
            assert_eq!(
                fs::read_to_string(&note).unwrap(),
                outside,
                "nothing was written"
            );
            assert!(has(&page, kept), "another group's result stays");
            assert_eq!(
                page.member_results.newest_first(&campaign.path).count(),
                round + 1,
                "round {round}: only the other group’s distinct removals remain"
            );
        }
    }

    #[test]
    fn integrity_d8_a_copied_group_keeps_both_files_and_offers_comparison() {
        let (dir, campaign, scout) = with_scout();
        let mut group = GroupDraft::new();
        group.name = "Scouts".into();
        group.add(scout);
        group.save(&campaign, &[]).unwrap();
        let copy = dir.path().join("Copied group.md");
        fs::copy(dir.path().join(group.path()), &copy).unwrap();
        let bytes = fs::read(&copy).unwrap();
        group.notes.loaded("My plan");
        assert!(group.save(&campaign, &[]).is_err());
        assert!(
            group
                .recovery
                .change
                .as_ref()
                .unwrap()
                .copies
                .contains(&"Copied group.md".into())
        );
        group.recovery.accept();
        let later = dir.path().join("Later copy.md");
        fs::write(&later, &bytes).unwrap();
        assert!(
            group.save(&campaign, &[]).is_err(),
            "the choice covered only the earlier copy"
        );
        assert!(
            group
                .recovery
                .change
                .as_ref()
                .unwrap()
                .copies
                .contains(&"Later copy.md".into())
        );
        group.recovery.accept();
        group.save(&campaign, &[]).unwrap();
        assert_eq!(fs::read(later).unwrap(), bytes);
        assert_eq!(fs::read(copy).unwrap(), bytes);
        assert!(
            fs::read_to_string(dir.path().join(group.path()))
                .unwrap()
                .contains("My plan")
        );
        group.notes.loaded("A later plan");
        assert!(group.save(&campaign, &[]).is_err());
        let path = group.path.clone();
        fs::write(dir.path().join(&path), "A plain note").unwrap();
        let mut page = Encounters {
            group_draft: Some(group),
            snapshot: Some(Snapshot::load(&campaign, &[]).unwrap()),
            ..Default::default()
        };
        page.group_disk_choice(
            &StateContext::new(),
            &campaign,
            &[],
            crate::design::DraftChoice::Discard,
        );
        assert!(page.error_text().unwrap().contains(&path));
        assert_eq!(
            page.group_draft.as_ref().unwrap().notes.as_str(),
            "A later plan"
        );
        assert!(page.group_disk().is_none(), "show the error in the editor");
    }

    #[test]
    fn the_search_adds_to_the_group_the_dm_chose_or_else_to_the_roster() {
        let scout = Uuid::new_v4();
        let mut draft = encounter_with_a_group(scout);
        let path = draft.groups[0].path().to_owned();
        draft.add_chosen(scout, false);
        assert_eq!(draft.setup.roster.len(), 1, "the roster, by default");
        assert_eq!(draft.groups[0].setup.members[0].count, 1);

        draft.add_to = Some(path);
        draft.add_chosen(scout, false);
        assert_eq!(draft.setup.roster.len(), 1);
        assert_eq!(draft.groups[0].setup.members[0].count, 2);

        draft.groups.clear();
        draft.add_chosen(scout, false);
        assert_eq!(draft.setup.roster.len(), 2);

        let more = |draft: &mut Draft| {
            draft.add_participant(scout, "Scout", false, None, AddAs::More(None));
        };
        let before = draft.setup.roster.clone();
        more(&mut draft);
        assert_eq!(draft.setup.roster[1].count(), 2);
        let undo = draft.take_new_results().pop().unwrap();
        draft.setup.roster.swap(0, 1);
        let guard = Uuid::new_v4();
        draft.add_participant(guard, "Guard", false, None, AddAs::More(None));
        assert!(undo.holds(&draft));
        draft.undo_result(&undo);
        assert_eq!(draft.setup.roster[0], before[1]);
        assert_eq!(draft.setup.roster[1], before[0]);
        assert_eq!(draft.setup.roster[2].creature, Some(EntryRef::id(guard)));
        more(&mut draft);
        assert_eq!(
            draft.setup.roster.len(),
            4,
            "only consecutive additions combine"
        );

        let slot = draft.setup.roster.last().unwrap().clone();
        for change in [
            "side",
            "initiative",
            "starting HP",
            "changes",
            "role",
            "maximum",
        ] {
            let mut row = slot.clone();
            match change {
                "side" => row.side = "watch".into(),
                "initiative" => {
                    row.extra.insert("initiative_group".into(), "wave".into());
                }
                "starting HP" => {
                    row.initial.insert("hp".into(), 7.into());
                }
                "changes" => {
                    row.overrides.insert("name".into(), "Captain".into());
                }
                "role" => row.controller = super::super::Slot::controller(true),
                "maximum" => row.count = super::super::RowCount::new(MAX_COUNT),
                _ => unreachable!(),
            }
            draft.setup.roster = vec![row.clone()];
            more(&mut draft);
            assert_eq!(draft.setup.roster.len(), 2, "{change}");
            assert_eq!(draft.setup.roster[0], row, "{change}");
        }
    }

    #[test]
    fn xp_uses_printed_values_or_standard_cr_rewards() {
        let entry = |creature: &str, body: &str| {
            Entry::parse(
                "c.md",
                &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: C\nsplat_creature: {creature}\n", Uuid::new_v4()), &format!("\n{body}\n")).expect("schema-2 fixture"),
            )
            .unwrap()
        };
        assert_eq!(
            creature_xp(&entry("{cr_text: '1/4 (XP 50; PB +2)'}", "")),
            Some(50)
        );
        assert_eq!(
            creature_xp(&entry(
                "{cr_text: '12 (XP 8,400, or 10,000 in lair; PB +4)'}",
                ""
            )),
            Some(8400)
        );
        assert_eq!(
            creature_xp(&entry("{}", "CR 3 (XP 700; PB +2)")),
            None,
            "Only the schema-2 Challenge row supplies CR"
        );
        assert_eq!(creature_xp(&entry("{cr_text: '3'}", "")), Some(700));
        assert_eq!(creature_xp(&entry("{}", "No such line.")), None);
        assert_eq!(
            creature_xp(&entry("{cr_text: '2 (450 XP; PB +2)'}", "")),
            Some(450),
            "the form four built-in creatures use"
        );
        assert_eq!(
            creature_xp(&entry("{cr_text: '0 (XP 0; PB +2)'}", "")),
            Some(0)
        );
    }

    #[test]
    fn a_creature_no_run_could_add_is_refused_when_the_group_is_saved() {
        let (dir, campaign) = temp_campaign(campaign);
        let id = Uuid::new_v4();
        splat_content_ui::test_support::write_note_fixture(
            dir.path(),
            "Blank.md",
            None,
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: Blank\nsplat_creature: {{}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let mut draft = GroupDraft::new();
        draft.add(id);
        let error = draft.save(&campaign, &[]).unwrap_err().into_text();
        assert!(
            error == "Blank: It has no maximum HP. Set it with this member’s Edit button.",
            "{error}"
        );
        draft.setup.members[0].overrides = serde_yaml_ng::from_str("{max_hp: {set: 9}}").unwrap();
        draft.save(&campaign, &[]).unwrap();
    }
}
