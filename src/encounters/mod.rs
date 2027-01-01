//! Campaign encounters and groups: the list, the open drafts, and the fights they start.

use crate::content_workspace::{Catalogue, CatalogueChange, EntryRef, note_id};
use crate::design::memo::{Changed, Kept, Memo, Revised, Revision, kept};
use crate::design::{self, Acts, Tone, colors, icons};
use crate::encounter_run::{Carry, FaultKind, RunGroup, ad_hoc::Npcs};
use crate::library::note_path;
use crate::persistence::{Campaign, Module};
use crate::state_context::StateContext;
use crate::{campaigns::Campaigns, party::Party};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use splat::content::{
    self, Entry,
    creature_filter::{Facets, Filter},
    links,
    list_formats::Column,
    overrides::{self, Overrides, Resolved},
    row_count::{self, RowCount},
    sides::{self, Role, Sides},
};
use splat_campaign::changes::{ANY, Seen};
use splat_content::matching::KeyedNames;
use splat_content_ui::note_draft::NoteBody;
use splat_content_ui::requests::{Ask, PlanRetry};
use splat_session_records::encounters::{PlannedIn, Template, Templates};
pub use splat_session_records::saved_runs::SavedRuns;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use uuid::Uuid;

/// The number of creatures in a result, when it is more than one.
pub fn times(count: u64) -> String {
    match count {
        1 => String::new(),
        count => format!("{count} × "),
    }
}

mod add_to;
mod changes;
mod check;
mod creature;
mod disk;
mod doc;
mod edit;
mod list;
mod open;
mod plan;
mod reading;
mod roster_words;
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

use check::{NameIndex, member_problem, unread_member_name};
use doc::{GroupSetup, Setup, changed_name, is_roll, notes_and_loot};
pub use plan::{FoundGroups, OwnerChoices, OwnerRevision};
use plan::{GroupList, PlanKept, claimed_groups, group_list, plan_offer};
use reading::{Basis, Reading};
use snapshot::Snapshot;

pub use crate::difficulty::{Rating, Word};
pub use add_to::AddPlace;
pub use changes::*;
pub use check::{
    At, Fault, NO_MAX_HP_CAUSE, PARTY_SOURCE, RosterFault, matching_name, member_fault,
    roster_faults,
};
pub(crate) use check::{EDIT_GROUP, PACKAGES_LINK};
pub use creature::{CopyTo, CreatureDraft, CreatureField, CreatureFields};
pub use disk::DiskView;
pub use doc::{Doc, Encounter, Form, Kind, Plan, ROLL, Row, Team, shown_name};
pub use edit::{Replacement, Roster, RowMove, Table};
pub use list::*;
pub use open::{EditorFocus, Open};
pub use runs::*;
pub use save::PendingSave;
pub use search::{DuplicateRepair, Found, ResultRow, ResultSort, UnusedCreature};
pub use settings::*;
#[cfg(any(test, feature = "test-support"))]
pub use snapshot::load_for_bench;
pub use snapshot::{Creature, Participant, Preview};
pub use splat_session_records::encounters::PlanFight;
pub use view::{Changing, Starting, SyncState};

const CAMPAIGN_READ: &str = "campaign-read";
const STILL_READING: &str = "Still reading this campaign.";
const BLOCKED_BY_CREATURE: &str = design::Unsaved::Creature.reason();
pub const ENCOUNTER_DRAFT: &str = "Encounter draft";
pub const GROUP_DRAFT: &str = "Group draft";
pub const CREATURE_DRAFT: &str = "Creature draft";

/// The half of a narrow editor on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NarrowPane {
    #[default]
    Roster,
    Add,
}

/// The runs that were read, and the open one with whether it ended.
type RunFacts = (Option<Revision>, Option<(Uuid, bool)>);

#[derive(Default)]
pub struct Encounters {
    active: Option<Campaign>,
    modules: Vec<Module>,
    snapshot: Option<Snapshot>,
    roster_words: roster_words::RosterWords,
    basis: Option<Basis>,
    reading: Reading,
    #[cfg(any(test, feature = "test-support"))]
    pub hold_reads: bool,
    world_texts: crate::world::texts::Texts,
    draft_editor: splat_content::recovery::Editor,

    // The editors.
    pub open: Open,
    /// The step owns the rows, even while an editor is parked or discarded.
    held_rosters: Vec<std::rc::Weak<creature::HeldRoster>>,
    pending_save: Option<save::PendingSave>,
    waiting: BTreeMap<Uuid, Open>,
    /// Only drafts with row actions participate in the keyboard history.
    waiting_rows: BTreeSet<Uuid>,
    /// Clean openings kept only for Undo and Redo. Never index or back these up as drafts.
    clean_history: BTreeMap<Uuid, Open>,
    drafts: list::DraftIndex,
    pub reveal: Option<Reveal>,
    rolls: open::Rolls,
    /// Results of files and drafts.
    pub acts: Acts<Encounters>,
    /// Words for the clipboard.
    pub copy: Option<String>,
    /// The unsaved settings of the other campaigns.
    parked: HashMap<Uuid, settings::Settings>,
    pub row_focus: Option<String>,
    pub row_added: Option<String>,
    /// The row that the list shows its details of, from its last draw.
    pub listed: Option<Listed>,
    pub focus_group: Option<Uuid>,
    pub pane: NarrowPane,
    pub search: String,
    pub sort: ResultSort,
    recent: Vec<Uuid>,
    finder: search::Finder,

    /// The read of the plan's fights, or why there is none.
    plan_read: Revised<(Option<Revision>, Option<String>)>,
    plan_kept: Memo<(Revision, Revision), PlanKept>,
    /// The links in the session plans, for a new name.
    plans: Revised<PlannedIn>,

    // Fights.
    run: Option<crate::encounter_run::Run>,
    /// The first read can find the last fight under a new name after a failed restart.
    missed_fight: Option<Uuid>,
    runs_known: Option<Uuid>,
    run_facts: Revised<RunFacts>,
    pub carry: Revised<Carry>,
    history_shown: Option<Uuid>,
    history_blocked: Option<&'static str>,
    continue_key: Option<(u64, Option<Uuid>, Option<Uuid>, bool)>,

    // The list.
    ledger_inputs: Revised<Option<list::LedgerInputs>>,
    ledger: Memo<Revision, Arc<Ledger>>,
    note_words: list::NoteWords,
    /// The name, the creatures and the sessions of each row, by its id.
    row_words: KeyedNames<String>,

    settings: settings::Settings,
    pub run_folder_focus: bool,

    // What the app does next.
    pub go_to_run: Option<RunEntry>,
    pub asks: Vec<Ask>,
}

impl Encounters {
    pub fn with_world_notes(notes: &crate::world::texts::Texts) -> Self {
        Self {
            world_texts: notes.clone(),
            ..Self::default()
        }
    }

    fn fail(&mut self, words: impl Into<String>) {
        self.acts.refuse(words);
    }

    /// Why the last act did nothing, for the page that asked for it.
    pub fn take_refusal(&mut self) -> Option<String> {
        self.acts.take_refusal()
    }

    // Reading.

    /// The session plans as last read.
    pub fn plans_read(&mut self, plans: &Revised<PlannedIn>) {
        if self.plans.revision() != plans.revision() {
            self.plans = plans.clone();
        }
    }

    pub fn busy(&self) -> bool {
        self.reading.busy()
    }

    pub fn is_read(&self) -> bool {
        self.snapshot.is_some()
    }

    fn change_campaign(&mut self, campaign: Option<Campaign>) {
        let id = campaign.as_ref().map(|c| c.id);
        let same = self.active.as_ref().map(|c| c.id) == id;
        self.ledger.forget();
        // Recovery reopens the campaign's local drafts, also after a folder change.
        self.reveal = None;
        self.missed_fight = None;
        self.open = Open::default();
        self.pending_save = None;
        self.waiting.clear();
        self.waiting_rows.clear();
        self.clean_history.clear();
        self.drafts = Default::default();
        if !same {
            self.recent.clear();
            self.rolls.clear();
            self.acts.campaign(id);
            self.settings.acts.clear();
            let settings = id
                .and_then(|id| self.parked.remove(&id))
                .unwrap_or_default();
            let kept = std::mem::replace(&mut self.settings, settings);
            if let Some(old) = &self.active {
                self.parked.insert(old.id, kept);
            }
        }
        self.snapshot = None;
        self.basis = None;
        self.active = campaign;
        self.end_read();
        if self.active.is_some() {
            self.reading.want();
        }
    }

    pub fn refresh_content(&mut self, campaigns: &Campaigns, change: Option<&CatalogueChange>) {
        if let (Some(own), Some(active)) = (&self.active, campaigns.active_campaign())
            && own.place() == active.place()
        {
            if change.is_none_or(|change| self.needs_catalogue(change)) {
                self.reading.want();
            } else if !self.reading.busy() && self.read_is_current(&active, campaigns.modules()) {
                // A file check can install a snapshot without updating the editor.
                // Lookup can confirm it, but its reply can predate our last save.
                self.refresh_editor();
            }
        }
    }

    fn read_is_current(&self, active: &Campaign, modules: &[Module]) -> bool {
        self.basis
            .as_ref()
            .is_some_and(|basis| basis.holds(active, modules))
    }

    // Never do this in read_now. Starting a fight must check the roster the DM saw.
    fn refresh_editor(&mut self) {
        self.keep_rolls(None);
        if let Some(snapshot) = &self.snapshot
            && let Err(error) = self.open.refresh(snapshot)
        {
            self.fail(error);
        }
        self.take_rolls();
    }

    /// Read the campaign again, as `Try again` beside a fault asks.
    pub fn reload(&mut self) {
        self.reading.want();
        self.asks.push(Ask::CampaignWritten);
    }

    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll_reads(ctx, campaigns);
        self.end_discards();
        self.note_run_facts();
    }

    fn poll_reads(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        #[cfg(any(test, feature = "test-support"))]
        if self.hold_reads {
            return;
        }
        let Some(active) = campaigns.active_campaign() else {
            if self.active.is_some() && !self.has_run() {
                self.change_campaign(None);
            }
            return;
        };
        let own = self.active.as_ref();
        if own.is_none_or(|own| own.id != active.id || own.path != active.path) {
            if own.is_some() && self.has_run() {
                return;
            }
            self.change_campaign(Some(active.clone()));
        }
        if self.modules != campaigns.modules() {
            self.modules = campaigns.modules().to_vec();
        }
        let first = self.snapshot.is_none();
        let since = (!first).then(|| self.note_words.seen());
        let read = self.reading.poll(&active, &self.modules, since, ctx);
        if !self.reading.busy() && read.is_none() && !self.read_is_current(&active, &self.modules) {
            self.reading.want();
        }
        self.active = Some(active);
        match read {
            Some((Ok(snapshot), basis)) => {
                self.install(snapshot, basis);
                self.refresh_editor();
                if let Some(active) = self.active.clone().filter(|_| !first) {
                    self.read_run_list(&active, false);
                }
            }
            Some((Err(error), basis)) => {
                self.basis = Some(basis);
                self.acts.warn(CAMPAIGN_READ, error);
            }
            None => {}
        }
        self.follow_run_folder();
    }

    /// A new snapshot or campaign ends the old read and its warning.
    /// A refusal in the editor can still need attention.
    fn end_read(&mut self) {
        self.reading = Reading::default();
        self.acts.changed(CAMPAIGN_READ);
    }

    fn install(&mut self, mut new: Snapshot, basis: Basis) {
        self.end_read();
        let Some(campaign) = &self.active else {
            return;
        };
        let folder = new.runs_directory(campaign);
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
        if (!self.waiting.is_empty() || !self.clean_history.is_empty())
            && let Ok(files) = disk::Files::new(&campaign.path, &new)
        {
            // A hidden Redo checks the same refreshed rows as the open editor.
            for open in self.clean_history.values_mut() {
                open.follow(&new, &files);
            }
            for (&id, open) in &mut self.waiting {
                let before = open.notes().revision();
                open.follow(&new, &files);
                if before == open.notes().revision() {
                    self.drafts.put_title(id, open);
                } else {
                    self.drafts.put(id, open);
                }
            }
        }
        self.settings.read(&new.options);
        self.note_words.follow(new.notes_read.take(), &new);
        if let Some(id) = self.missed_fight.take() {
            let row = new.runs.rows.unique(id);
            self.reveal =
                Some(row.map_or(Reveal::NoRow, |row| Reveal::Row(run_row_id(&row.target()))));
        }
        self.snapshot = Some(new);
        self.basis = Some(basis);
        self.note_run_folder();
    }

    // The open drafts.

    pub fn unsaved(&self) -> bool {
        self.run_not_saved().is_some()
            || !self.waiting.is_empty()
            || self.open.kept()
            || self.settings_unsaved()
            || self.edited_folder().is_some()
    }

    pub fn dirty(&self) -> bool {
        self.has_run() || self.unsaved()
    }

    pub fn builder_open(&self) -> bool {
        self.open.draft.is_some()
    }

    pub fn editor_open(&self) -> bool {
        self.open.draft.is_some() || self.open.group.is_some()
    }

    /// Whether the open editor lies over the list with the row of this act: another note or a fight.
    pub fn editor_covers(&self, owner: &str) -> bool {
        // Reader additions belong to the opening, even while its saved note is listed.
        if let Some(key) = owner.strip_prefix("roster:") {
            return !self.owns_row_act(key);
        }
        let note = owner.strip_prefix("note:");
        let open = self.open.id().map(|id| id.to_string());
        self.editor_open()
            && (owner.starts_with("run:") || note.is_some_and(|id| open.as_deref() != Some(id)))
    }

    pub fn draft_dirty(&self) -> bool {
        self.encounter_dirty() || self.creature_dirty()
    }

    pub fn encounter_dirty(&self) -> bool {
        self.open.dirty(self.snapshot.as_ref())
    }

    pub fn draft_name(&self) -> Option<String> {
        self.open.title().map(|(_, name)| name)
    }

    pub fn draft_kind(&self) -> &'static str {
        if self.open.group.is_some() {
            "Group"
        } else {
            "Encounter"
        }
    }

    /// Bring the keyboard back to the name of the open draft.
    pub fn refocus_draft(&mut self) {
        self.open.focus = Some(EditorFocus::Name);
    }

    /// The groups of the open encounter are read once, when nothing else is read.
    pub fn read_owned_groups(&mut self) {
        let root = self.active.as_ref().map(|active| active.path.clone());
        if let (Some(root), Some(snapshot), Some(draft)) =
            (root, &self.snapshot, &mut self.open.draft)
            && !draft.groups_read
            && !self.reading.busy()
        {
            draft.read_groups(&root, snapshot, &self.waiting);
            // Reopening a group as a card must not give it two row histories.
            for card in &mut draft.groups {
                if let Some(mut prior) = self.clean_history.remove(&card.id)
                    && let Some(group) = prior.group
                {
                    prior
                        .row_acts
                        .move_owner(group.key, &mut self.open.row_acts);
                    *card = group;
                }
            }
            self.take_rolls();
        }
    }

    /// What stops a save of the open editor.
    pub fn fault(&self) -> Option<Fault> {
        let snapshot = self.snapshot.as_ref()?;
        match (&self.open.draft, &self.open.group) {
            (Some(draft), _) => draft.fault(snapshot),
            (None, group) => group.as_ref()?.fault(snapshot, None),
        }
    }

    pub fn save_state(&self, fault: Option<&Fault>) -> design::Save<'static> {
        let (wrong, waits) = match fault {
            Some(fault) if fault.tone == Tone::Info => (None, Some(fault.words.clone().into())),
            Some(fault) => (Some(fault.words.clone().into()), None),
            None => (None, self.snapshot.is_none().then(|| STILL_READING.into())),
        };
        design::Save {
            changed: self.encounter_dirty(),
            wrong,
            waits,
            failed: self.save_error().is_some(),
            saved: self.open.saved == Some(Ok(())),
            ..Default::default()
        }
    }

    pub fn save_error(&self) -> Option<&str> {
        self.open.saved.as_ref()?.as_ref().err().map(String::as_str)
    }

    /// Leave the editor for the list, or for the session that opened it.
    pub fn back(&mut self) {
        let ask = match self.open.retry.take() {
            Some(line) => Some(Ask::BackToFight(line)),
            None => self
                .open
                .from_session
                .map(|id| Ask::BackToSession(id, self.open.id())),
        };
        self.leave_for_list();
        self.asks.extend(ask);
    }

    pub fn toggle_row(&mut self, key: &str) {
        let open = self.open.expanded.as_deref() == Some(key);
        self.open.expanded = (!open).then(|| key.to_owned());
    }
}
