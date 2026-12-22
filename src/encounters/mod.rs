//! Campaign encounters and groups: the list, the open drafts, and the fights they start.

use crate::content_workspace::{Catalogue, EntryRef, note_id};
use crate::design::memo::{Changed, Memo, Revised, Revision};
use crate::design::{self, Acts, Tone, colors, icons};
use crate::encounter_run::{FaultKind, RunDeletions, RunGroup};
use crate::library::note_path;
use crate::persistence::{Campaign, Module};
use crate::state_context::StateContext;
use crate::{campaigns::Campaigns, party::Party};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    self, Entry,
    creature_filter::{Facets, Filter, Query},
    links,
    list_formats::Column,
    overrides::{self, Overrides, Resolved},
    row_count::{self, RowCount},
    sides::{self, Role, Sides},
};
use splat_campaign::changes::{ANY, Seen};
use splat_content_ui::note_draft::NoteBody;
use splat_session_records::encounters::{Template, Templates};
pub use splat_session_records::saved_runs::SavedRuns;
#[cfg(any(test, feature = "test-support"))]
pub use splat_session_records::walks::rows_walked;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use uuid::Uuid;

mod changes;
mod check;
mod creature;
mod disk;
mod doc;
mod edit;
mod list;
mod plan;
mod reading;
mod recovery;
mod runs;
mod save;
mod search;
mod settings;
mod snapshot;
#[cfg(any(test, feature = "test-support"))]
mod testing;
#[cfg(test)]
mod tests;
mod view;

use check::{NameIndex, matching_name, member_problem, shown_as, unread_member_name};
use doc::{GroupSetup, Setup, changed_name, notes_and_loot};
use plan::{GroupList, PlanKept, claimed_groups, group_list, plan_offer};
use reading::{Basis, Reading};
use snapshot::{Creature, Snapshot};

pub use changes::*;
pub use check::{
    At, Fault, NO_MAX_HP_CAUSE, PARTY_SOURCE, RosterFault, member_fault, roster_faults,
};
pub(crate) use check::{EDIT_GROUP, PACKAGES_LINK};
pub use creature::{CopyTo, CreatureDraft, CreatureField, CreatureFields};
pub use disk::DiskView;
pub use doc::{Doc, Encounter, Form, Kind, Plan, Row, Team};
pub use edit::{Roster, RowMove, Table};
pub use list::*;
pub use plan::PlanOpen;
pub use runs::*;
pub use search::{DuplicateRepair, Found, ResultRow, ResultSort, UnusedCreature};
pub use settings::*;
#[cfg(any(test, feature = "test-support"))]
pub use snapshot::load_for_bench;
pub use snapshot::{Participant, Preview};
pub use splat_session_records::encounters::PlanFight;
pub use view::{Changing, Starting, SyncState};

const STILL_READING: &str = "Still reading this campaign.";
const BLOCKED_BY_DRAFT: &str = design::Unsaved::Encounter.reason();
const BLOCKED_BY_CREATURE: &str = design::Unsaved::Creature.reason();
pub const ENCOUNTER_DRAFT: &str = "Encounter draft";
pub const GROUP_DRAFT: &str = "Group draft";
pub const CREATURE_DRAFT: &str = "Creature draft";
pub const RUN_SETTINGS_DRAFT: &str = "Run settings draft";
/// The result of a save of the open editor.
pub const SAVED: &str = "saved";

/// The half of a narrow editor on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NarrowPane {
    #[default]
    Roster,
    Add,
}

/// The runs that were read, and the open one with whether it ended.
type RunFacts = (Option<Revision>, Option<(Uuid, bool)>);

pub struct Encounters {
    active: Option<Campaign>,
    modules: Vec<Module>,
    snapshot: Option<Snapshot>,
    basis: Option<Basis>,
    reading: Reading,
    #[cfg(any(test, feature = "test-support"))]
    pub hold_reads: bool,
    world_texts: crate::world::texts::Texts,
    draft_editor: splat_content::recovery::Editor,

    // The editors.
    pub draft: Option<Encounter>,
    pub group: Option<Doc<Team>>,
    creature: Option<CreatureDraft>,
    /// Results of the rows of the open editor.
    pub row_acts: Acts<Encounters>,
    /// Results of files and drafts.
    pub acts: Acts<Encounters>,
    /// The results of the other campaigns: an Undo can hold the only copy of the DM's words.
    parked: HashMap<Uuid, (Acts<Encounters>, RunDeletions, settings::Settings)>,
    save_failed: Option<String>,
    pub expanded: Option<String>,
    pub row_focus: Option<String>,
    pub row_added: Option<String>,
    pub focus_name: bool,
    pub focus_search: bool,
    pub focus_group: Option<Uuid>,
    pub pane: NarrowPane,
    pub search: String,
    pub sort: ResultSort,
    recent: Vec<Uuid>,
    finder: search::Finder,

    // The session or plan that opened the editor.
    pub from_session: Option<Uuid>,
    plan_on_save: bool,
    group_in_plan: bool,
    pub saved_for_plan: Option<Result<String, String>>,
    pub renamed_group: Option<(String, String)>,
    plan_read: Revised<Option<Revision>>,
    plan_kept: Memo<(Revision, Revision), PlanKept>,

    // Fights.
    run: Option<crate::encounter_run::Run>,
    runs_known: Option<Uuid>,
    run_facts: Revised<RunFacts>,
    pub carry: Option<crate::encounter_run::Carry>,
    pub deleted_run: RunDeletions,
    /// An ended fight to show in History.
    pub reveal_run: Option<PathBuf>,
    history_shown: Option<Uuid>,
    history_blocked: Option<&'static str>,
    continue_key: Option<(u64, Option<Uuid>, Option<Uuid>, bool)>,

    // The list.
    ledger_inputs: Revised<Option<list::LedgerInputs>>,
    ledger: Memo<Revision, Arc<Ledger>>,
    ledger_clock: crate::encounter_run::WordsClock,

    settings: settings::Settings,
    run_folder_focus: bool,

    // What the app does next.
    /// A file was written: the other pages read again.
    pub saved: bool,
    pub go_to_run: Option<RunEntry>,
    pub peek: Option<Uuid>,
    pub wants_session: Option<Uuid>,
    pub wants_run_folder: bool,
    pub wants_rule: Option<Uuid>,
}

impl design::DraftOwner for Encounters {
    fn unsaved(&self, draft: design::Unsaved) -> bool {
        match draft {
            design::Unsaved::Group => self.group.as_ref().is_some_and(Doc::dirty),
            design::Unsaved::Encounter => self.draft.as_ref().is_some_and(Encounter::dirty),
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
            active: None,
            modules: Vec::new(),
            snapshot: None,
            basis: None,
            reading: Reading::default(),
            #[cfg(any(test, feature = "test-support"))]
            hold_reads: false,
            world_texts: notes.texts().clone(),
            draft_editor: Default::default(),
            draft: None,
            group: None,
            creature: None,
            row_acts: Acts::default(),
            acts: Acts::default(),
            parked: HashMap::new(),
            save_failed: None,
            expanded: None,
            row_focus: None,
            row_added: None,
            focus_name: false,
            focus_search: false,
            focus_group: None,
            pane: NarrowPane::Roster,
            search: String::new(),
            sort: ResultSort::Name,
            recent: Vec::new(),
            finder: Default::default(),
            from_session: None,
            plan_on_save: false,
            group_in_plan: false,
            saved_for_plan: None,
            renamed_group: None,
            plan_read: Default::default(),
            plan_kept: Default::default(),
            run: None,
            runs_known: None,
            run_facts: Default::default(),
            carry: None,
            deleted_run: RunDeletions::default(),
            reveal_run: None,
            history_shown: None,
            history_blocked: None,
            continue_key: None,
            ledger_inputs: Default::default(),
            ledger: Default::default(),
            ledger_clock: Default::default(),
            settings: Default::default(),
            run_folder_focus: false,
            saved: false,
            go_to_run: None,
            peek: None,
            wants_session: None,
            wants_run_folder: false,
            wants_rule: None,
        }
    }

    fn fail(&mut self, words: impl Into<String>) {
        self.acts.refuse(words);
    }

    /// Why the last act did nothing, for the page that asked for it.
    pub fn take_refusal(&mut self) -> Option<String> {
        let refusal = self.acts.newest_first().find(|act| Acts::is_refusal(act))?;
        let (id, words) = (refusal.id, refusal.words.clone());
        self.acts.dismiss(id);
        Some(words)
    }

    // Reading.

    pub fn busy(&self) -> bool {
        self.reading.busy()
    }

    pub fn is_read(&self) -> bool {
        self.snapshot.is_some()
    }

    /// Another campaign is open: nothing of the old one stays.
    fn enter(&mut self, campaign: Campaign) {
        let same = self
            .active
            .as_ref()
            .is_some_and(|old| old.id == campaign.id);
        self.show(None, None);
        if !same {
            self.recent.clear();
            let (acts, runs, settings) = self.parked.remove(&campaign.id).unwrap_or_default();
            let kept = (
                std::mem::replace(&mut self.acts, acts),
                std::mem::replace(&mut self.deleted_run, runs),
                std::mem::replace(&mut self.settings, settings),
            );
            if let Some(old) = &self.active {
                self.parked.insert(old.id, kept);
            }
        }
        self.reveal_run = None;
        self.snapshot = None;
        self.basis = None;
        self.active = Some(campaign);
        self.reading.want();
    }

    pub fn refresh_content(&mut self, _: &StateContext, campaigns: &Campaigns, _: &Path) {
        let active = campaigns.active_campaign();
        let same = |own: &Campaign| {
            active
                .as_ref()
                .is_some_and(|active| own.id == active.id && own.path == active.path)
        };
        if self.active.as_ref().is_some_and(same) {
            self.reading.want();
        }
    }

    /// Read the campaign again, as the Reload button asks.
    pub fn reload(&mut self) {
        self.reading.want();
        self.saved = true;
    }

    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll_reads(ctx, campaigns);
        self.note_run_facts();
    }

    fn poll_reads(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        #[cfg(any(test, feature = "test-support"))]
        if self.hold_reads {
            return;
        }
        let Some(active) = campaigns.active_campaign() else {
            return;
        };
        let own = self.active.as_ref();
        if own.is_none_or(|own| own.id != active.id || own.path != active.path) {
            if own.is_some() && self.dirty() {
                return;
            }
            self.enter(active.clone());
        }
        if self.modules != campaigns.modules() {
            self.modules = campaigns.modules().to_vec();
        }
        let first = self.snapshot.is_none();
        let read = self.reading.poll(&active, &self.modules, first, ctx);
        let holds = |basis: &Basis| basis.holds(&active, &self.modules);
        if !self.reading.busy()
            && read.is_none()
            && self.basis.as_ref().is_some_and(|basis| !holds(basis))
        {
            self.reading.want();
        }
        self.active = Some(active);
        match read {
            Some((Ok(snapshot), basis)) => {
                self.install(snapshot, basis);
                if let Some(active) = self.active.clone().filter(|_| !first) {
                    self.read_run_list(&active, None);
                }
            }
            Some((Err(error), basis)) => {
                self.basis = Some(basis);
                self.fail(error);
            }
            None => {}
        }
        self.follow_run_folder();
    }

    fn install(&mut self, mut new: Snapshot, basis: Basis) {
        let Some(campaign) = &self.active else {
            return;
        };
        let folder = new.runs_directory(campaign);
        let moved = |old: &Snapshot| old.runs_directory(campaign) != folder;
        if self.snapshot.as_ref().is_some_and(moved) {
            self.deleted_run = RunDeletions::default();
        }
        match &mut self.snapshot {
            Some(old) if old.runs_directory(campaign) == folder => {
                std::mem::swap(&mut old.runs, &mut new.runs);
            }
            _ if new.runs.known() => {}
            _ => new.read_runs(campaign, snapshot::Again::First),
        }
        if let Some(old) = &self.snapshot {
            new.keep_names(old);
        }
        if let Some(run) = &mut self.run {
            run.run_index = new.runs.index.clone();
        }
        self.settings.read(&new.options);
        self.snapshot = Some(new);
        self.basis = Some(basis);
        self.note_run_folder();
    }

    // The open drafts.

    pub fn unsaved(&self) -> bool {
        self.run_not_saved().is_some()
            || self.draft_dirty()
            || self.settings_unsaved()
            || self.edited_folder().is_some()
    }

    pub fn dirty(&self) -> bool {
        self.has_run() || self.unsaved()
    }

    pub fn builder_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn editor_open(&self) -> bool {
        self.draft.is_some() || self.group.is_some() && !self.group_in_plan
    }

    pub fn draft_dirty(&self) -> bool {
        self.encounter_dirty() || self.creature_dirty()
    }

    pub fn encounter_dirty(&self) -> bool {
        self.draft.as_ref().is_some_and(Encounter::dirty)
            || self.group.as_ref().is_some_and(Doc::dirty)
    }

    pub fn draft_name(&self) -> Option<String> {
        let group = self.group.as_ref().map(|group| group.name.clone());
        self.draft
            .as_ref()
            .map(|draft| draft.name.clone())
            .or(group)
    }

    pub fn draft_word(&self) -> &'static str {
        if self.group.is_some() {
            GROUP_DRAFT
        } else {
            ENCOUNTER_DRAFT
        }
    }

    pub fn draft_kind(&self) -> &'static str {
        if self.group.is_some() {
            "Group"
        } else {
            "Encounter"
        }
    }

    /// Bring the keyboard back to the name of the open draft.
    pub fn refocus_draft(&mut self) {
        self.focus_name = true;
    }

    /// The groups of the open encounter are read once, when nothing else is read.
    pub fn read_owned_groups(&mut self) {
        let root = self.active.as_ref().map(|active| active.path.clone());
        if let (Some(root), Some(snapshot), Some(draft)) = (root, &self.snapshot, &mut self.draft)
            && !draft.groups_read
            && !self.reading.busy()
        {
            draft.read_groups(&root, snapshot);
        }
    }

    /// What stops a save of the open editor.
    pub fn fault(&self) -> Option<Fault> {
        let snapshot = self.snapshot.as_ref()?;
        match (&self.draft, &self.group) {
            (Some(draft), _) => draft.fault(snapshot),
            (None, group) => group.as_ref()?.fault(snapshot, None),
        }
    }

    pub fn save_state(&self, fault: Option<&Fault>) -> design::Save<'static> {
        let reading = self.snapshot.is_none().then(|| STILL_READING.into());
        design::Save {
            changed: self.encounter_dirty(),
            wrong: fault.map(|fault| fault.words.clone().into()),
            waits: reading,
            conflict: false,
            failed: self.save_failed.is_some(),
            saved: self.acts.of(SAVED).is_some(),
        }
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_failed.as_deref()
    }

    /// Leave the editor for the list, or for the session that opened it.
    pub fn back(&mut self) {
        let session = self.from_session;
        self.show(None, None);
        self.wants_session = session;
    }

    pub fn draft_path(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.path.as_str())
    }

    pub fn toggle_row(&mut self, key: &str) {
        let open = self.expanded.as_deref() == Some(key);
        self.expanded = (!open).then(|| key.to_owned());
    }
}
