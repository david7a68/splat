//! A fight: its participants and turn, its file, its Undo, and what the DM typed for it.
use crate::state_context::StateContext;
#[path = "encounter_run/ad_hoc.rs"]
pub mod ad_hoc;
#[path = "encounter_run/dock.rs"]
pub mod dock;
pub use splat_campaign::encounter_run::effect;
#[path = "encounter_run/arrivals.rs"]
pub mod arrivals;
#[path = "encounter_run/command.rs"]
mod command;
#[path = "encounter_run/loot.rs"]
pub mod loot;
#[path = "encounter_run/notes.rs"]
pub mod notes;
#[path = "encounter_run/rolling.rs"]
pub mod rolling;
#[path = "encounter_run/save.rs"]
mod save;
#[path = "encounter_run/start.rs"]
pub mod start;
#[path = "encounter_run/sync.rs"]
mod sync;
#[path = "encounter_run/view.rs"]
pub mod view;
use crate::design::memo::Revised;
use crate::encounter_settings::{Grouping, GroupingWords, Initiative};
pub(crate) use command::keyed;
pub use command::{Command, TableStep, mode_label};
use command::{arrival_name, change_words, roll_block_first, roll_block_name};
use save::{Fault, Step, Storage};
#[cfg(test)]
use splat_campaign::encounter_run::Changes;
pub use splat_campaign::encounter_run::{
    AddedFrom, Carry, FightRow, MAX_PARTICIPANTS, NOBODY_PRESENT, Participant, Phase,
};
pub use splat_campaign::encounter_run::{FightSummary, fight_summary, party_at_end};
use splat_campaign::encounter_run::{Recovery, SheetShadow, read_saved_bytes};
pub use splat_campaign::encounter_run::{is_player, party_member};
pub use sync::PartySync;
use sync::{recognized_condition, remote_identity};

const UNDO_LIMIT: usize = 100;

pub enum RunFile {
    Read(Box<Run>),
    Unread(UnreadRunFile),
}

impl RunFile {
    pub fn read(path: &Path, campaign: Uuid) -> Self {
        let read = read_saved_bytes(path)
            .map_err(|detail| (UnreadCause::Open, detail))
            .and_then(|bytes| {
                use splat_campaign::encounter_run::{ListedFault, listed_file};
                let saved = listed_file(path, &bytes, campaign).map_err(|fault| match fault {
                    ListedFault::Foreign(detail) => (UnreadCause::Foreign, detail),
                    ListedFault::Invalid(detail) => (UnreadCause::NotARun, detail),
                })?;
                Run::from_saved(path, bytes, saved).map_err(|detail| (UnreadCause::NotARun, detail))
            });
        match read {
            Ok(run) => Self::Read(Box::new(run)),
            Err((cause, detail)) => Self::Unread(UnreadRunFile::new(path, cause, &detail)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnreadCause {
    Open,
    NotARun,
    Foreign,
    NotAFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadRunFile {
    pub path: Arc<Path>,
    pub name: Arc<str>,
    pub cause: UnreadCause,
    pub words: Arc<str>,
    pub detail: Arc<str>,
}

impl UnreadRunFile {
    pub fn new(path: &Path, cause: UnreadCause, detail: &str) -> Self {
        let name: Arc<str> = path
            .file_name()
            .map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into(),
            )
            .into();
        let words = match cause {
            UnreadCause::Open | UnreadCause::NotAFile => {
                format!("Splat cannot open {name} in the run folder.")
            }
            UnreadCause::NotARun | UnreadCause::Foreign => {
                format!("Splat cannot read {name} in the run folder as a run of this campaign.")
            }
        };
        Self {
            path: path.into(),
            name,
            cause,
            words: format!("{words} Whether it holds an unfinished fight is unknown.").into(),
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct RunFolder {
    pub runs: splat_session_records::saved_runs::SavedRuns,
    pub unread: imbl::OrdMap<PathBuf, UnreadRunFile>,
}
#[cfg(test)]
struct ListedRuns {
    runs: Vec<SavedRunInfo>,
    unread: Vec<UnreadRunFile>,
}

#[path = "encounter_run/index.rs"]
mod index;
pub use ad_hoc::RunCreature;
pub use effect::Condition;
pub(crate) use index::RunIndex;
#[cfg(any(test, feature = "test-support"))]
pub use index::folder_work;
use serde_yaml_ng::{Mapping, Value};
use splat::content::inspiration::Inspiration;
#[cfg(test)]
use splat::content::overrides::{Base, Overrides};
use splat::{content::Entry, execution::dice::Random};
use splat_party::party::calendar_time;
pub use splat_session_records::encounter_run::{
    DeletedRun, RunDeletions, RunFolderFault, RunTarget, SETUP_HEADING, SavedRunInfo, Standing,
    find_run,
};
use splat_session_records::encounter_run::{prep_parts, state_words};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;
pub use view::change_preview;

#[derive(Default)]
enum Dialog {
    #[default]
    None,
    End,
    Stop(crate::combat_sync::StopSync),
}

impl Run {
    fn dialog_moved(&mut self) {
        self.page.focus = self.ending().then_some(FocusTarget::Outcome);
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        if matches!(self.dialog, Dialog::None) && !self.closing {
            self.dialog = dialog;
        }
        self.dialog_moved();
    }

    pub fn ask_end(&mut self) {
        if self.outcome.is_empty()
            && let Some(outcome) = self.outcome_before_continue()
        {
            self.outcome = outcome.to_owned();
        }
        self.open_dialog(Dialog::End);
    }

    pub fn ask_close(&mut self) {
        self.closing = true;
        self.dialog_moved();
    }

    pub fn dismiss_dialog(&mut self) {
        if !std::mem::take(&mut self.closing) && self.ending() {
            self.dialog = Dialog::None;
        }
        self.dialog_moved();
    }

    pub fn back_to_fight(&mut self) {
        self.dismiss_dialog();
        if matches!(self.dialog, Dialog::None) {
            self.page.return_to_side();
        }
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    pub fn ending(&self) -> bool {
        matches!(self.dialog, Dialog::End) && !self.closing
    }

    pub fn stopping(&self) -> Option<&crate::combat_sync::StopSync> {
        match &self.dialog {
            Dialog::Stop(review) => Some(review),
            _ => None,
        }
    }
}

pub use splat_session_records::encounters::PlannedGroups;

pub use splat_content_ui::roster::{FaultKind, GroupMember, MemberFault, RunGroup, grouped_number};
type State = splat_campaign::encounter_run::State;
type SavedRun = splat_campaign::encounter_run::SavedRun;

/// A row's HP and temporary HP from its sheet, before another fight's HP came over them.
type SheetValues = Vec<(usize, Option<i64>, i64)>;

struct SetupHp {
    index: usize,
    sheet: (Option<i64>, i64),
    assigned: (Option<i64>, i64, Option<i64>),
}

fn hp_values(p: &Participant) -> (Option<i64>, i64, Option<i64>) {
    (p.hp(), p.temporary_hp, p.max_hp)
}

/// The HP that came over from another fight or a rest.
pub struct CarriedHp {
    saved: bool,
    from: String,
    sheets: SheetValues,
    missing: Vec<String>,
    used_at: Option<usize>,
}

/// What the newest step added or moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Creature,
    Joined,
    Moved,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FocusTarget {
    FirstMissing,
    Begin,
    Roster,
    Amount,
    Outcome,
    Side,
    Arrival(ad_hoc::ArrivalFocus),
    Row(String, RowFocus),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowFocus {
    SetupTotal,
    InlineTotal,
    CorrectTotal,
    Changes,
    Conditions,
    InlineEffect,
    OtherEffect,
    Heal,
    Tag,
    Note,
}

impl Run {
    pub fn focus_row(&mut self, index: usize, field: RowFocus) {
        self.page.focus = self
            .state()
            .participants
            .get(index)
            .map(|p| FocusTarget::Row(p.key.clone(), field));
    }
}

#[path = "encounter_run/page.rs"]
mod page;
pub use page::RunPage;

#[derive(Default)]
pub struct Run {
    pub(crate) run_index: RunIndex,
    pub(crate) copied: Option<splat_campaign::changes::Seen>,
    draft_editor: splat_content::recovery::Editor,
    draft_owner: Uuid,
    state: State,
    initiative: Initiative,
    storage: Option<Storage>,
    unsaved: bool,
    fault: Option<Fault>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    next_step: u64,
    undo_refused: Option<String>,
    /// The result of an add from another page, with its Undo, until the next step.
    pub added: crate::design::Acts<Run>,
    dm_steps: usize,
    revision: Revised<u64>,
    syncs: BTreeMap<usize, crate::combat_sync::CombatSync>,
    spent_inspiration: BTreeSet<String>,
    sync_shadows: BTreeMap<usize, SheetShadow>,
    /// Why there is nothing to undo after a sheet changed the fight.
    undo_boundary: Option<String>,
    last_initiative: Option<usize>,
    automatic_hp: Vec<SetupHp>,
    pub page: RunPage,
    pub name: String,
    pub id: Uuid,
    pub source: Uuid,
    pub roster_source: Option<(PathBuf, String)>,
    roster_stamp: Option<(Option<std::time::SystemTime>, u64)>,
    pub roster_faults: Vec<crate::encounters::RosterFault>,
    roster_fault_keys: BTreeMap<String, usize>,
    pub roster_names: BTreeMap<String, String>,
    roster_names_revision: Option<Uuid>,
    dock: rolling::Dock,
    interrupted: Option<rolling::Interrupted>,
    inspiration: Option<Inspiration>,
    sheet_inspiration: BTreeMap<usize, bool>,
    pub recovery: Recovery,
    portraits: BTreeMap<String, Option<PathBuf>>,
    portraits_read: Option<Instant>,
    pub arrival_offer: arrivals::ArrivalOffer,
    reads_from: Option<Uuid>,
    pub carried: Option<CarriedHp>,
    pub rest_order: u64,
    standalone: Option<dock::StandaloneRoll>,
    recharged: Option<Recharged>,
    pub note_fields: BTreeMap<String, String>,
    pub dice: String,
    pub dice_error: Option<String>,
    pub outcome: String,
    pub error: Option<String>,
    pub setup_details: String,
    dialog: Dialog,
    closing: bool,
    pub effect_fields: BTreeMap<String, dock::EffectField>,
    pub heal_fields: BTreeMap<String, String>,
    pub tag_fields: BTreeMap<String, String>,
    pub keep_party_synced: bool,
    pub connected: bool,
    pub simulate_connection: bool,
    pub notice: Option<String>,
    pub notice_summary: Option<String>,
    totals: std::collections::HashMap<String, String>,
    pub setup_inputs: BTreeMap<usize, String>,
    pub recording_notice: Option<&'static str>,
    pub copy_label: Option<String>,
    pub account_status: Option<crate::design::Status<'static>>,
    pub continue_blocked: Option<&'static str>,
    pub unend_refused: Option<&'static str>,
    reopened: bool,
    pub prep_refusal: Option<PrepRefusal>,
    pub content: Option<Arc<crate::lookup::ContentIndex>>,
    pub sheet: Option<Arc<splat::character::EntitySnapshot>>,
    pub sheet_for: Option<usize>,
    pub for_note: Option<String>,
    pub copy_failure: Option<String>,
    pub groups: Option<Arc<Vec<Arc<RunGroup>>>>,
    pub scale: Option<Arc<crate::difficulty::Scale>>,
    creatures: ad_hoc::CreatureSearch,
    pub planned: PlannedGroups,
    pub ad_hoc: ad_hoc::AdHoc,
    pub group_totals: BTreeMap<Uuid, String>,
    pub party: Option<Arc<Vec<Arc<RunCreature>>>>,
    pub member_totals: BTreeMap<Uuid, String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Panel {
    #[default]
    Reference,
    Conditions,
    Record,
    Log,
    Encounter,
    Groups,
}
pub const MAX_FROM_SHEET: &str =
    "Maximum HP comes from the D&D Beyond sheet while sync is on. Stop sync to change it here.";
const SET_HP_FIRST: &str = "Set current and maximum HP in Correct first.";
const REST_STEP: &str = "full HP after long rest";
const REST_LOG: &str = "Party HP is full after the long rest.";
pub(crate) const SAVED_HP_STEP: &str = "use saved HP";
const SESSION_HP_STEP: &str = "change starting HP";
const END_STEP: &str = "end encounter";
pub const NEXT_STEP: &str = "next turn";
const CONTINUE_STEP: &str = "continue fight";
const UNDO_NOT_KEPT: &str = "Nothing to undo since reopening";
pub const SAVED_HP_USED: &str = "Party HP set to the saved values.";
pub const CLOSE_BLOCKED: &str =
    "Wait for pending sync changes, resolve conflicts, or stop party sync before closing.";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedHp {
    None,
    Offered,
    Used,
}
pub const CONTINUE_LATER: &str = "This fight cannot go on: a later fight or rest was played. Start another fight to play it again.";
const CONTINUE_NO_EVENT: &str =
    "This fight cannot go on: it is not on the Timeline. Start another fight to play it again.";
const CONTINUE_LATER_GONE: &str = "This fight cannot go on: a later fight or rest was played.";
const CONTINUE_NO_EVENT_GONE: &str = "This fight cannot go on: it is not on the Timeline.";
pub(crate) fn continue_reason(reason: &'static str, encounter_exists: bool) -> &'static str {
    match reason {
        CONTINUE_LATER if !encounter_exists => CONTINUE_LATER_GONE,
        CONTINUE_NO_EVENT if !encounter_exists => CONTINUE_NO_EVENT_GONE,
        _ => reason,
    }
}
const CONTINUE_NEEDS_TIMELINE: &str =
    "Splat cannot read Timeline.md. Fix it on the Timeline page to continue this fight.";
const CONTINUE_DISK_CHANGED: &str =
    "Timeline.md changed on disk. Settle it on the Timeline page to continue this fight.";

fn roster_fault_keys(
    entry: &Entry,
    faults: &[crate::encounters::RosterFault],
) -> BTreeMap<String, usize> {
    let lines: BTreeSet<usize> = faults.iter().map(|fault| fault.line).collect();
    let Some(owned) = splat::content::list_formats::owned_table(&entry.body, false) else {
        return BTreeMap::new();
    };
    owned
        .table
        .rows
        .iter()
        .filter_map(|row| {
            let first = row.first()?;
            let line = first.line + entry.body_line.saturating_sub(1);
            lines.contains(&line).then(|| {
                let key = owned
                    .cell(row, splat::content::list_formats::Column::Note)
                    .and_then(|note| splat::content::list_formats::machine(&note.value, "slot"))
                    .unwrap_or_else(|| format!("actor_line_{line}"));
                (key, line)
            })
        })
        .collect()
}

pub(crate) fn continue_blocked(
    events: &[crate::timeline::Event],
    readable: bool,
    run: Uuid,
) -> Option<&'static str> {
    use crate::timeline::{ContinueFault, can_continue};

    can_continue(readable.then_some(events), run)
        .err()
        .map(|fault| match fault {
            ContinueFault::Unreadable => CONTINUE_NEEDS_TIMELINE,
            ContinueFault::MissingEvent => CONTINUE_NO_EVENT,
            ContinueFault::LaterPlay => CONTINUE_LATER,
        })
}
pub struct Strip {
    pub round: u64,
    pub current: Option<String>,
    pub next: Option<String>,
    pub conflict: Option<String>,
    pub sync_stopped: bool,
    pub unsent: Vec<String>,
    pub sync_error: Option<String>,
    pub not_saved: bool,
    pub running: bool,
    pub name: String,
}

#[derive(Clone)]
pub struct Recharged {
    die: i64,
    name: String,
    words: String,
    step: usize,
}

/// Words that the DM typed and no file of the run has yet, by row key.
#[derive(Clone, Debug)]
pub enum Draft {
    Note(String),
    Effect(String),
    Rest(String),
    Creature,
    Outcome,
}

impl Run {
    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn rows(&self) -> &[Participant] {
        &self.state.participants
    }

    pub fn syncs(&self) -> &BTreeMap<usize, crate::combat_sync::CombatSync> {
        &self.syncs
    }

    pub fn sync_editor(&mut self, index: usize) -> Option<&mut crate::combat_sync::CombatSync> {
        self.syncs.get_mut(&index)
    }

    pub fn initiative(&self) -> &Initiative {
        &self.initiative
    }

    pub fn revision(&self) -> &Revised<u64> {
        &self.revision
    }

    pub(crate) fn set_sides(&mut self, sides: splat::content::sides::Sides) {
        self.state.sides = sides;
        self.state.keep_sides();
    }

    pub fn new(
        source: Uuid,
        name: String,
        mut participants: Vec<Participant>,
        setup_details: String,
    ) -> Result<Self, String> {
        if participants.is_empty() {
            return Err("Add at least one participant before running the encounter.".into());
        }
        let mut counts = BTreeMap::new();
        for p in &participants {
            *counts.entry(p.name.clone()).or_insert(0) += 1;
        }
        let single = |(name, count): (&String, &i32)| (*count == 1).then(|| name.clone());
        let mut used: BTreeSet<String> = counts.iter().filter_map(single).collect();
        let mut seen = BTreeMap::new();
        for p in participants.iter_mut().filter(|p| counts[&p.name] > 1) {
            let count = seen.entry(p.name.clone()).or_insert(0);
            loop {
                *count += 1;
                let name = format!("{} {count}", p.name);
                if used.insert(name.clone()) {
                    p.name = name;
                    break;
                }
            }
        }
        let (seed, _) = crate::hermetic::new_uuid().as_u64_pair();
        let mut state = State {
            order: (0..participants.len()).collect(),
            participants,
            log: vec!["Fight prepared from the saved encounter.".into()],
            random: Random::seeded(seed.swap_bytes()),
            ..State::default()
        };
        state.keep_sides();
        let id = Uuid::new_v4();
        Ok(Self::from_state(id, source, name, state, setup_details))
    }

    fn from_state(id: Uuid, source: Uuid, name: String, state: State, details: String) -> Self {
        Self {
            page: RunPage::new(&state.phase),
            state,
            unsaved: true,
            name,
            id,
            source,
            draft_owner: id,
            setup_details: details,
            ..Self::default()
        }
    }

    fn untouched_setup(&self, pending_forms: bool) -> bool {
        !pending_forms
            && self.state.phase == Phase::Setup
            && self.steps.is_empty()
            && !self.reopened
            && self.undo_boundary.is_none()
            && !self.has_inputs()
    }

    fn drafts(&self) -> Vec<Draft> {
        let mut drafts = Vec::new();
        for (index, p) in self.rows().iter().enumerate() {
            let key = || p.key.clone();
            if self
                .note_fields
                .get(&p.key)
                .is_some_and(|words| !words.is_empty())
            {
                drafts.push(Draft::Note(key()));
            }
            if self
                .effect_fields
                .get(&p.key)
                .is_some_and(|field| !field.words.is_empty())
            {
                drafts.push(Draft::Effect(key()));
            }
            if self
                .syncs
                .get(&index)
                .is_some_and(|sync| sync.preparing_rest())
            {
                drafts.push(Draft::Rest(key()));
            }
        }
        drafts.extend(self.ad_hoc.has_input().then_some(Draft::Creature));
        drafts.extend((!self.ended() && !self.outcome.is_empty()).then_some(Draft::Outcome));
        drafts
    }

    pub fn has_inputs(&self) -> bool {
        !self.drafts().is_empty()
    }

    fn draft_words(&self, draft: &Draft) -> String {
        let (field, key) = match draft {
            Draft::Note(key) => ("DM note", key),
            Draft::Effect(key) => ("effect", key),
            Draft::Rest(key) => ("rest", key),
            Draft::Creature => return self.ad_hoc.draft_words(),
            Draft::Outcome => return "outcome".to_owned(),
        };
        let name = self
            .row_of(key)
            .map(|index| self.rows()[index].shown_name());
        format!("{field} for {}", name.unwrap_or_default())
    }

    pub fn draft_locations(
        &self,
    ) -> impl Iterator<Item = (String, String, impl Fn(&mut Run) + use<>)> {
        self.drafts().into_iter().map(|draft| {
            let id = format!("{draft:?}");
            (self.draft_words(&draft), id, move |run: &mut Run| {
                run.review(&draft)
            })
        })
    }

    pub fn draft_fields(&self) -> String {
        let fields = self.drafts();
        let fields: Vec<_> = fields.iter().map(|draft| self.draft_words(draft)).collect();
        splat_campaign::and_list(&fields)
    }

    pub fn review_draft(&mut self) {
        if let Some(draft) = self.drafts().first() {
            self.review(draft);
        }
    }

    fn review(&mut self, draft: &Draft) {
        if self.ended() {
            return;
        }
        self.page.wants_side_closed = true;
        let (key, panel, field) = match draft {
            Draft::Creature => return self.show_arrivals(),
            Draft::Outcome if self.state.phase == Phase::Running => {
                return self.open_dialog(Dialog::End);
            }
            Draft::Outcome => return,
            Draft::Note(key) => (key, Panel::Record, Some(RowFocus::Note)),
            Draft::Effect(key) => (key, Panel::Conditions, Some(RowFocus::OtherEffect)),
            Draft::Rest(key) => (key, Panel::Record, None),
        };
        if let Some(index) = self.row_of(key) {
            self.select(index);
            self.page.show(panel);
            self.page.focus = None;
            if let Some(field) = field {
                self.focus_row(index, field);
            }
        }
    }

    pub fn remove_untouched_setup(&self, pending_forms: bool) -> Option<String> {
        use splat_campaign::file_batch::{OwnFile, Refusal, Written, remove_read};
        if !self.untouched_setup(pending_forms) {
            return None;
        }
        let storage = self.storage.as_ref()?;
        match remove_read(&storage.path, storage.bytes()?).forget_own(OwnFile::Generated) {
            Written::Done(()) | Written::Refused(Refusal::Changed | Refusal::Exists) => None,
            outcome => outcome.words(&storage.path),
        }
    }

    /// Take the party's HP from `carry`, and keep each sheet's own HP beside it.
    pub(super) fn starting_hp(&mut self, rows: Vec<usize>, carry: Option<&Carry>) {
        let mut sheets = Vec::new();
        for index in rows {
            let p = &mut self.state.participants[index];
            let sheet = (p.hp(), p.temporary_hp);
            if carry.is_some_and(|carry| p.carry_over(carry).is_some()) {
                sheets.push((index, sheet.0, sheet.1));
            }
            let assigned = hp_values(p);
            self.automatic_hp.push(SetupHp {
                index,
                sheet,
                assigned,
            });
        }
        let Some(carry) = carry else {
            return;
        };
        self.rest_order = carry.rest_order;
        if !sheets.is_empty() {
            let (line, last) = if carry.full && carry.values.is_empty() {
                (REST_LOG.to_owned(), REST_STEP.to_owned())
            } else {
                (
                    format!("Party HP carried over from {}.", carry.from),
                    format!("party HP carried over from {}", carry.from),
                )
            };
            self.state.log.push(line);
            self.state.last_change = Some(last);
        }
        self.carried = Some(CarriedHp::over(carry, sheets));
        self.changed();
    }

    /// Another session's fight now comes before this one: use its HP where the DM changed none.
    pub fn switch_setup_session(&mut self, carry: Option<&Carry>) {
        if self.state.phase != Phase::Setup
            || self.automatic_hp.is_empty()
            || self.keep_party_synced
        {
            return;
        }
        let (rows, syncs) = (&self.state.participants, &self.syncs);
        self.automatic_hp.retain(|row| {
            hp_values(&rows[row.index]) == row.assigned && !syncs.contains_key(&row.index)
        });
        let mut commands = Vec::new();
        let mut sheets = Vec::new();
        for row in &self.automatic_hp {
            let mut next = rows[row.index].clone();
            next.set_hp(row.sheet.0);
            next.temporary_hp = row.sheet.1;
            if carry.is_some_and(|carry| next.carry_over(carry).is_some()) {
                sheets.push((row.index, row.sheet.0, row.sheet.1));
            }
            if hp_values(&next) != row.assigned {
                commands.extend(set_hp(row.index, next.hp(), next.max_hp, next.temporary_hp));
            }
        }
        if !commands.is_empty() {
            let line = "Starting HP changed with the session.";
            if let Err(error) = self.hp_step(commands, SESSION_HP_STEP, line) {
                self.error = Some(error);
                return;
            }
            for row in &mut self.automatic_hp {
                row.assigned = hp_values(&self.state.participants[row.index]);
            }
        }
        self.carried = carry.map(|carry| CarriedHp::over(carry, sheets));
    }

    pub fn remember_rest(&mut self, order: u64) {
        if self.state.phase == Phase::Setup && order > self.rest_order {
            self.rest_order = order;
            self.changed();
        }
    }

    /// The party had a long rest since this setup was saved.
    pub fn rest_saved_setup(&mut self, order: u64) {
        if self.state.phase != Phase::Setup || order <= self.rest_order {
            return;
        }
        let mut sheets = Vec::new();
        for (index, p) in self.state.participants.iter_mut().enumerate() {
            if is_player(p) && p.max_hp.is_some() {
                sheets.push((index, p.hp(), p.temporary_hp));
                p.set_hp(p.max_hp);
                p.temporary_hp = 0;
            }
        }
        for step in &mut self.steps {
            for (index, ..) in &sheets {
                let old = step.state.participants.get_mut(*index);
                let now = &self.state.participants[*index];
                if let Some(old) = old.filter(|old| old.name == now.name && old.max_hp.is_some()) {
                    old.set_hp(old.max_hp);
                    old.temporary_hp = 0;
                }
            }
        }
        self.undone.clear();
        self.state.last_change = Some(REST_STEP.into());
        self.state.log.push(REST_LOG.into());
        self.carried = Some(CarriedHp {
            saved: true,
            from: "the long rest".into(),
            sheets,
            missing: Vec::new(),
            used_at: None,
        });
        self.rest_order = order;
        self.changed();
    }

    pub fn arrival_now(&self) -> Option<Arrival> {
        self.steps.last()?.arrival
    }

    fn saved_hp(&self) -> SavedHp {
        let Some(carried) = self.carried.as_ref().filter(|carried| carried.saved) else {
            return SavedHp::None;
        };
        if carried.used_at == Some(self.steps.len()) && self.last_step() == Some(SAVED_HP_STEP) {
            return SavedHp::Used;
        }
        let full = |(index, ..): &(usize, Option<i64>, i64)| {
            let p = self.rows().get(*index);
            p.is_some_and(|p| p.hp() == p.max_hp && p.temporary_hp == 0)
        };
        if !carried.sheets.is_empty() && carried.sheets.iter().all(full) {
            SavedHp::Offered
        } else {
            SavedHp::None
        }
    }

    fn use_saved_hp(&mut self) -> Result<(), String> {
        if self.saved_hp() != SavedHp::Offered {
            return Err("The party’s HP changed after the long rest.".into());
        }
        let commands = self.sheet_hp(false);
        self.hp_step(commands, SAVED_HP_STEP, SAVED_HP_USED)?;
        let len = self.steps.len();
        if let Some(carried) = &mut self.carried {
            carried.used_at = Some(len);
        }
        Ok(())
    }

    /// Several HP changes as one step with its own name and Log line.
    fn hp_step(&mut self, commands: Vec<Command>, name: &str, line: &str) -> Result<(), String> {
        let start = self.state.log.len();
        self.apply(Command::FromSheets(commands))?;
        self.state.log.insert(start, line.into());
        self.state.last_change = Some(name.into());
        if let Some(step) = self.steps.last_mut() {
            step.label = name.into();
        }
        Ok(())
    }

    /// The carried rows back at their own HP; with `differs`, only the ones that differ now.
    fn sheet_hp(&self, differs: bool) -> Vec<Command> {
        let mut commands = Vec::new();
        for (index, hp, temp) in self.carried.iter().flat_map(|carried| &carried.sheets) {
            let Some(p) = self.rows().get(*index) else {
                continue;
            };
            let reading = self.syncs.get(index).is_some_and(|sync| sync.ready());
            if !differs || (!reading && (p.hp(), p.temporary_hp) != (*hp, *temp)) {
                commands.extend(set_hp(*index, *hp, p.max_hp, *temp));
            }
        }
        commands
    }

    fn back_to_sheets(&self) -> Option<(String, Command)> {
        let carried = self.carried.as_ref()?;
        if carried.saved && self.saved_hp() != SavedHp::Offered {
            return None;
        }
        let commands = self.sheet_hp(true);
        (!commands.is_empty()).then(|| (carried.from.clone(), Command::FromSheets(commands)))
    }

    fn carry_missing(&self) -> Option<String> {
        let missing = &self.carried.as_ref()?.missing;
        (!missing.is_empty()).then(|| {
            format!(
                "Could not read the run of {}, so that fight’s HP did not carry over.",
                missing.join(", ")
            )
        })
    }

    pub fn prep(&self) -> (&str, Option<&str>) {
        prep_parts(&self.setup_details)
    }

    pub fn current(&self) -> Option<usize> {
        let state = &self.state;
        (state.phase == Phase::Running)
            .then(|| state.order[state.cursor])
            .filter(|&at| state.participants[at].present)
    }

    pub fn next_up(&self) -> Option<usize> {
        let (order, cursor) = (&self.state.order, self.state.cursor);
        let after = (1..=order.len()).map(|step| order[(cursor + step) % order.len()]);
        after
            .filter(|_| self.state.phase == Phase::Running)
            .find(|index| self.rows()[*index].present)
            .filter(|index| Some(*index) != self.current())
    }

    pub fn recharge_result(&self) -> Option<&Recharged> {
        self.recharged
            .as_ref()
            .filter(|recharged| recharged.step == self.dm_steps)
    }

    pub fn roll_table(
        &mut self,
        roll: crate::roll_table::TableRoll,
    ) -> Result<crate::roll_table::ResolvedRoll, String> {
        let mut random = self.state.random.clone();
        let result = roll.resolve(&mut random)?;
        self.apply(Command::TableRoll(TableStep {
            dice: roll.dice,
            random,
            line: result.line().to_owned(),
        }))?;
        Ok(result)
    }
    pub fn add_group(&mut self, group: Arc<RunGroup>, total: Option<i64>) -> Result<(), String> {
        self.apply(Command::AddGroup(group, total))
    }

    /// Add a planned group from another page. The page shows the result with its Undo.
    pub fn join_from_plan(&mut self, group: Arc<RunGroup>) -> Result<(), String> {
        if let Some(why) = group.blocked_for(Some(self.source)) {
            return Err(why.to_owned());
        }
        let name = group.name.clone();
        self.apply(Command::AddGroup(group, None))?;
        if let Some(step) = self.steps.last_mut() {
            step.planned = true;
        }
        self.say_added("plan", &name);
        Ok(())
    }

    /// The newest step was an add from the page `from`.
    pub fn say_added(&mut self, from: &str, name: &str) {
        let step = self.steps.last().map(|step| step.id);
        self.added.done(
            from,
            format!("Added “{name}” to the fight."),
            format!("Undo: add {name}"),
            move |run: &mut Run| {
                if run.steps.last().map(|step| step.id) != step {
                    return Err("The fight changed after this.".into());
                }
                run.travel(false)
            },
        );
    }

    fn encounter_exists(&self) -> bool {
        self.content.as_ref().is_none_or(|index| {
            index
                .position(self.source)
                .is_some_and(|at| index.items[at].entry.kind == "encounter")
        })
    }
    pub fn continue_words(&self) -> Option<&'static str> {
        self.continue_blocked
            .map(|reason| continue_reason(reason, self.encounter_exists()))
    }

    pub fn unend(&mut self, timeline: &mut crate::timeline::Book) {
        if !self.ended() {
            return;
        }
        self.continue_blocked = if timeline.read_if_changed() {
            continue_blocked(timeline.events(), timeline.unreadable().is_none(), self.id)
        } else {
            Some(CONTINUE_DISK_CHANGED)
        };
        self.unend_refused = self.continue_words();
        if self.unend_refused.is_none() {
            self.run_command(Command::Continue);
        }
    }

    /// The answer to Continue ends when its reason does.
    pub fn answer_still_stands(&mut self) {
        if self.unend_refused != self.continue_words() {
            self.unend_refused = None;
        }
    }

    pub(crate) const UNSETTLED: &'static str = CONTINUE_DISK_CHANGED;

    fn outcome_before_continue(&self) -> Option<&str> {
        let mut steps = self.steps.iter();
        let step = steps.rfind(|step| step.label == CONTINUE_STEP)?;
        match &step.state.phase {
            Phase::Ended { outcome } if !outcome.is_empty() => Some(outcome),
            _ => None,
        }
    }

    pub fn log_text(&self) -> String {
        format!("{}\n\n{}", self.name, self.state.log.join("\n"))
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        use splat_content::recovery::{Kind, RunField};
        let storage = self.storage.as_ref();
        if storage.is_none_or(|file| Some(file.campaign) != drafts.campaign()) {
            return;
        }
        let owner = format!("run/{}", self.id);
        if self.draft_owner != self.id {
            drafts.move_run(self.draft_owner, self.id);
            self.draft_owner = self.id;
        }
        for index in 0..self.rows().len() {
            let p = &self.state.participants[index];
            let row = format!("{owner}/{}/{}", p.definition.id, p.key);
            let field = |field| Kind::run(&row, field);
            let (claim, saved) =
                drafts.claim::<(String, String)>(&self.draft_editor, field(RunField::Note));
            if let Some((mut before, words)) = saved {
                command::append_note(&mut before, &words);
                if p.notes != before {
                    self.note_fields.entry(p.key.clone()).or_insert(words);
                }
            }
            let note = self
                .note_fields
                .get(&p.key)
                .filter(|words| !words.is_empty());
            if note.is_some() || !self.unsaved {
                claim.changes(drafts, note.is_some(), || {
                    note.map(|words| (&p.notes, words))
                });
            }
            let (claim, saved) = drafts.claim(&self.draft_editor, field(RunField::Effect));
            if let Some(words) = saved {
                let field = self.effect_fields.entry(p.key.clone()).or_default();
                if field.words.is_empty() {
                    field.words = words;
                }
            }
            let words = self.effect_fields.get(&p.key).map(|field| &field.words);
            let words = words.filter(|words| !words.is_empty());
            claim.changes(drafts, words.is_some(), || words);
            if let Some(sync) = self.syncs.get_mut(&index) {
                sync.recover_rest(drafts, &row);
            }
        }
        let arrival = Kind::run(&owner, RunField::Arrival);
        let saved = !self.unsaved;
        self.ad_hoc
            .recover(drafts, &self.draft_editor, arrival, &self.state, saved);
        if self.ended() && self.unsaved {
            return;
        }
        let outcome = Kind::run(&owner, RunField::Outcome);
        let (claim, saved) = drafts.claim(&self.draft_editor, outcome);
        let open = !self.ended();
        if let Some(words) = saved.filter(|_| open && self.outcome.is_empty()) {
            self.outcome = words;
        }
        claim.changes(drafts, open && !self.outcome.is_empty(), || &self.outcome);
    }

    pub fn ended(&self) -> bool {
        matches!(self.state.phase, Phase::Ended { .. })
    }

    pub fn side_names(&self) -> Vec<String> {
        let mut sides: Vec<String> = Vec::new();
        for p in self.rows() {
            if !sides.contains(&p.side) {
                sides.push(p.side.clone());
            }
        }
        sides
    }

    pub fn arrivals_in_run(&self) -> BTreeMap<Uuid, (usize, Option<i64>)> {
        let rows = self.rows().iter().enumerate();
        rows.filter_map(|(index, p)| Some((p.added_from.as_ref()?.group_id, (index, p.initiative))))
            .collect()
    }

    pub fn select_arrival(&mut self, index: usize) {
        if index < self.rows().len() {
            self.select(index);
            self.page.show(Panel::Reference);
            self.page.scroll = true;
        }
    }

    fn follow_turn(&mut self) {
        self.interrupted = None;
        if let Some(current) = self.current() {
            self.page.follow_turn(current);
        }
        self.page.scroll = true;
        self.clear_targets();
        self.dock.turn();
    }

    pub fn roll_choices(&self) -> Vec<Grouping> {
        let grouped = |p: &Participant| p.npc && p.initiative_group.is_some();
        let has_group = self.rows().iter().any(grouped);
        Grouping::ALL
            .into_iter()
            .filter(|mode| *mode != Grouping::Explicit || has_group)
            .collect()
    }

    pub fn strip(&self) -> Strip {
        use crate::combat_sync::SyncState;
        let name = |index: usize| self.rows()[index].shown_name();
        Strip {
            round: self.state.round,
            current: self.current().map(name),
            next: self.next_up().map(name),
            conflict: self.first_sync_in(SyncState::Conflict).map(name),
            sync_stopped: self.syncs.values().any(|sync| sync.session_lost()),
            unsent: self.stranded_names(),
            sync_error: self.first_sync_in(SyncState::Error).map(name),
            not_saved: self.fault.is_some(),
            running: self.state.phase == Phase::Running,
            name: self.name.clone(),
        }
    }

    pub fn party_now(&self) -> BTreeMap<Uuid, FightRow> {
        let players = self.rows().iter().filter(|p| is_player(p));
        players
            .map(|p| (p.definition.id, FightRow::from(p)))
            .collect()
    }

    pub fn tell(&mut self, words: String) {
        self.notice = Some(words);
    }

    pub fn keeps_saved_hp(&self) -> (Uuid, bool) {
        (self.id, self.state.phase == Phase::Running)
    }

    pub fn timeline_fact(&self) -> crate::timeline::RunFact {
        use crate::timeline::RunState;
        crate::timeline::RunFact {
            id: self.id,
            copied_from: self.recovery.copied_from,
            name: self.name.clone(),
            round: self.state.round,
            state: match &self.state.phase {
                Phase::Setup => RunState::Setup,
                Phase::Running => RunState::Running,
                Phase::Ended { outcome } => RunState::Ended(outcome.clone()),
            },
            steps: self.dm_steps,
        }
    }

    pub fn next_turn(&mut self) {
        self.run_command(Command::Next);
    }

    pub fn wanted_sheet(&self) -> Option<String> {
        remote_identity(self.rows().get(self.panel_row())?).map(|(_, id)| id)
    }
    pub fn set_sheet(&mut self, record: Option<&Arc<splat::character::EntitySnapshot>>) {
        let row = self.panel_row();
        let unchanged = self.sheet_for == Some(row)
            && match (&self.sheet, record) {
                (Some(old), Some(new)) => old.same_sheet(new),
                (None, None) => true,
                _ => false,
            };
        if !unchanged {
            self.sheet = record.cloned();
            self.sheet_for = Some(row);
            if let Some(record) = record {
                self.note_sheet_inspiration(row, record.initial.inspiration);
            }
        }
    }
}

impl CarriedHp {
    fn over(carry: &Carry, sheets: SheetValues) -> Self {
        Self {
            saved: false,
            from: carry.from.clone(),
            sheets,
            missing: carry.missing.clone(),
            used_at: None,
        }
    }
}

fn set_hp(row: usize, hp: Option<i64>, max: Option<i64>, temp: i64) -> [Command; 2] {
    [Command::Health(row, hp, max), Command::TempHp(row, temp)]
}

const PORTRAIT_REREAD: Duration = Duration::from_secs(30);

impl Run {
    pub fn refresh_portraits(&mut self) {
        let fresh = |read: Instant| read.elapsed() < PORTRAIT_REREAD;
        if self.portraits_read.is_some_and(fresh) {
            return;
        }
        self.portraits_read = Some(Instant::now());
        let (Some(storage), Ok(cache)) = (&self.storage, crate::hermetic::character_cache()) else {
            return;
        };
        let players = self.rows().iter().filter_map(remote_identity);
        self.portraits = players
            .map(|(remote, id)| {
                let portrait = cache.find_portrait(storage.campaign, &remote, &id);
                (id, portrait)
            })
            .collect();
    }

    pub fn row_art(&self, ctx: &StateContext, p: &Participant) -> Option<PathBuf> {
        match remote_identity(p) {
            Some((_, id)) => self.portraits.get(&id).cloned().flatten(),
            None => crate::art::entry_art(ctx, &p.definition),
        }
    }
    pub fn state_words(&self, paused: bool) -> String {
        state_words(self.state.round, paused, self.ended())
    }

    fn mark_closed(&mut self) {
        let Some(storage) = &self.storage else {
            return;
        };
        let folder = storage.path.parent();
        let latest = folder.and_then(|folder| {
            let mut files = self.run_index.files();
            files.latest(folder, storage.campaign).ok()
        });
        let latest = latest.unwrap_or(self.recovery.closed_order);
        self.recovery.closed_order = latest.saturating_add(1);
        self.changed();
    }

    pub fn source(&self) -> Uuid {
        self.source
    }
    pub fn follow_prep(&mut self, encounter: Uuid, prep: &str) -> bool {
        if self.source != encounter {
            return false;
        }
        let details = match self.setup_details.split_once(SETUP_HEADING) {
            Some((_, technical)) => format!("{}\n\n{SETUP_HEADING}{technical}", prep.trim()),
            None => prep.trim().to_owned(),
        };
        if details == self.setup_details {
            return false;
        }
        self.setup_details = details;
        self.changed();
        true
    }
    pub fn set_inspiration(&mut self, inspiration: Option<Inspiration>) {
        self.inspiration = inspiration;
    }

    pub fn guard_campaign(&mut self, root: &Path) {
        if let Some(storage) = &mut self.storage {
            storage.root = root.to_owned();
        }
        if self.state.phase == Phase::Setup
            && let Ok((entries, _)) = splat::content::read_directory(root)
            && let Some(entry) = entries.iter().find(|entry| entry.id == self.source)
        {
            self.roster_source = Some((root.to_owned(), entry.path.clone()));
            let mut name = |id: String, name: &String| self.roster_names.insert(id, name.clone());
            for p in &self.state.participants {
                name(p.definition.id.to_string(), &p.definition.name);
            }
            for entry in &entries {
                name(entry.id.to_string(), &entry.name);
                if let Some(key) = &entry.key {
                    name(key.clone(), &entry.name);
                }
            }
            self.refresh_roster_faults();
        }
    }

    pub fn set_reads(
        &mut self,
        from: Uuid,
        groups: &Arc<Vec<Arc<RunGroup>>>,
        scale: &Arc<crate::difficulty::Scale>,
    ) {
        if self.reads_from.replace(from) != Some(from) {
            self.groups = Some(Arc::clone(groups));
            self.scale = Some(Arc::clone(scale));
        }
    }

    pub fn set_roster_names(&mut self, revision: Uuid, names: &BTreeMap<String, String>) {
        if self.roster_names_revision != Some(revision) {
            self.roster_names.extend(names.clone());
            self.roster_names_revision = Some(revision);
            self.roster_stamp = None;
        }
    }
    pub fn refresh_roster_faults(&mut self) {
        let Some((root, path)) = &self.roster_source else {
            return;
        };
        let path = root.join(path);
        let Ok(metadata) = fs::metadata(&path) else {
            self.roster_faults.clear();
            self.roster_fault_keys.clear();
            self.roster_stamp = None;
            return;
        };
        let stamp = (metadata.modified().ok(), metadata.len());
        if self.roster_stamp == Some(stamp) {
            return;
        }
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(entry) = splat::content::Entry::parse(&path.to_string_lossy(), &text)
        {
            self.roster_faults = crate::encounters::roster_faults(&entry, &self.roster_names);
            self.roster_fault_keys = roster_fault_keys(&entry, &self.roster_faults);
            self.roster_stamp = Some(stamp);
        }
    }
    pub fn roster_fault_line(&self, key: &str) -> Option<usize> {
        self.roster_fault_keys.get(key).copied()
    }

    pub fn open(path: &Path, campaign: Uuid) -> Result<Self, String> {
        let bytes = read_saved_bytes(path)?;
        let saved = splat_campaign::encounter_run::reopen_file(path, &bytes, campaign)?;
        Self::from_saved(path, bytes, saved)
    }

    fn from_saved(path: &Path, bytes: Vec<u8>, saved: SavedRun) -> Result<Self, String> {
        let (details, lines) = (saved.setup_details, saved.state.log.len());
        let mut run = Self::from_state(saved.id, saved.source, saved.name, saved.state, details);
        let folder = path.parent().ok_or("Invalid run location")?;
        let mut storage = Storage::new(path.into(), folder.to_owned(), saved.campaign);
        storage.holds(bytes.into(), lines);
        run.storage = Some(storage);
        run.unsaved = false;
        run.recovery = saved.recovery;
        run.initiative = saved.initiative;
        run.inspiration = saved.inspiration;
        run.spent_inspiration = saved.spent_inspiration;
        run.rest_order = saved.rest_order;
        run.keep_party_synced = saved.keep_party_synced;
        run.reopened = true;
        run.page.scroll = true;
        let state = &run.state;
        let (panel, row) = match state.phase {
            Phase::Setup => (Panel::Encounter, 0),
            Phase::Running => (Panel::Reference, state.order[state.cursor]),
            Phase::Ended { .. } => (Panel::Log, 0),
        };
        run.page.select_row(row);
        run.page.show(panel);
        Ok(run)
    }

    #[cfg(test)]
    fn list(directory: &Path, campaign: Uuid) -> Result<ListedRuns, RunFolderFault> {
        let folder = RunIndex::default().files().list(directory, campaign)?;
        Ok(ListedRuns {
            runs: folder.runs.iter().cloned().collect(),
            unread: folder.unread.values().cloned().collect(),
        })
    }

    pub fn live_info(&self) -> Option<SavedRunInfo> {
        let path = self.path()?.to_path_buf();
        let saved_at = crate::hermetic::file_time(&path);
        Some(self.info(path, saved_at, false))
    }

    pub fn info(&self, path: PathBuf, saved_at: Option<u64>, paused: bool) -> SavedRunInfo {
        let state = &self.state;
        let mut label = self.state_words(paused);
        let (standing, outcome) = match &state.phase {
            Phase::Ended { outcome } => (Standing::Ended, outcome.clone()),
            _ => (Standing::Unfinished, String::new()),
        };
        let last = state.last_change.as_ref().or(state.log.last());
        if !outcome.trim().is_empty() {
            label = format!("{outcome} · {label}");
        } else if let Some(last) = last.filter(|_| paused && standing == Standing::Unfinished) {
            let round = format!("Round {}: ", state.round);
            let last = last.strip_prefix(&round).unwrap_or(last);
            label.push_str(&format!(" · {LAST_CHANGE}{last}"));
        }
        let copy_number = self.recovery.copy_number;
        if copy_number > 0 {
            label.insert_str(0, &format!("Copy {copy_number} · "));
        }
        let baseline = self
            .storage
            .as_ref()
            .and_then(|file| file.baseline.as_ref());
        let unsent = self.unsent_players().filter(|_| self.keep_party_synced);
        SavedRunInfo {
            id: Some(self.id),
            source: self.source,
            encounter: self.name.clone(),
            label,
            standing,
            outcome,
            round: state.round,
            saved_at,
            unsent: unsent.map(|(_, p)| p.name.clone()).collect(),
            seen: baseline.map(|(_, print)| *print),
            path,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PrepRefusal {
    Draft(crate::design::Unsaved),
    Other(String),
}

impl PrepRefusal {
    pub fn reason(&self) -> &str {
        match self {
            Self::Draft(draft) => draft.reason(),
            Self::Other(words) => words,
        }
    }
}

pub(crate) const LAST_CHANGE: &str = "Last: ";

pub(crate) fn saved_time(at: u64, now: u64) -> (String, Option<u64>) {
    let date = (at / 86_400 + 2) * 86_400;
    if now >= date {
        return (calendar_date(at), None);
    }
    let age = now.saturating_sub(at);
    (
        crate::party::fetch_age(age),
        Some(at.saturating_add(next_age(age)).min(date)),
    )
}

fn next_age(age: u64) -> u64 {
    match age {
        0..60 => 60,
        60..3600 => (age / 60 + 1) * 60,
        3600..86400 => (age / 3600 + 1) * 3600,
        _ => (age / 86_400 + 1) * 86_400,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WordsClock {
    made: u64,
    until: u64,
}

impl WordsClock {
    pub fn new(made: u64, until: Option<u64>) -> Self {
        Self {
            made,
            until: until.unwrap_or(u64::MAX),
        }
    }

    pub fn at(&self, now: u64) -> u64 {
        if (self.made..self.until).contains(&now) {
            self.made
        } else {
            now
        }
    }
}

pub use splat_content_ui::roster::calendar_date;

#[cfg(any(test, feature = "test-support"))]
impl Run {
    pub fn fixture_state(&mut self) -> &mut State {
        self.count_step();
        &mut self.state
    }
    pub fn fixture_only_sync(&mut self, row: usize) {
        self.syncs.retain(|i, _| *i == row);
    }
    pub fn fixture_disk_conflict(&mut self, on: bool) {
        self.fault = on.then_some(Fault::Changed(None));
    }
    #[cfg(test)]
    pub fn hurt_for_test(&mut self, index: usize, amount: i64, condition: &str) {
        self.apply(Command::Damage(index, amount)).unwrap();
        let condition = Command::Condition(index, condition.into());
        self.apply(condition).unwrap();
    }
    #[cfg(test)]
    pub fn combat_state_for_test(&self, index: usize) -> (Option<i64>, Vec<String>) {
        let p = &self.rows()[index];
        (p.hp(), p.conditions.iter().map(Condition::words).collect())
    }
    pub fn note_sheet_update(&mut self, lines: &[String]) {
        let before = self.state.clone();
        let named = |(at, p): (usize, &Participant)| {
            lines
                .iter()
                .any(|line| line.starts_with(&p.name))
                .then_some(at)
        };
        let rows: Vec<_> = self.rows().iter().enumerate().filter_map(named).collect();
        let removed = self.reconcile_sync_history(&before, &rows, &[]);
        self.note_sync_changes(lines, &[], removed);
    }
    pub fn participant_stats(&self, index: usize) -> (String, Option<i64>, bool) {
        let p = &self.rows()[index];
        (p.name.clone(), p.max_hp, p.present)
    }
    pub fn participant_count(&self) -> usize {
        self.rows().len()
    }
    pub fn individual_roll_keys(&self) -> Vec<String> {
        self.rows().iter().map(|p| p.key.clone()).collect()
    }
    pub fn keeps_party_synced(&self) -> bool {
        self.keep_party_synced
    }
    pub fn hp_of(&self, index: usize) -> Option<i64> {
        self.rows()[index].hp()
    }
    pub fn simulate_connection(&mut self) {
        self.simulate_connection = true;
    }

    pub fn simulate_no_steps(&mut self) {
        self.steps.clear();
    }
    pub fn simulate_fresh_live_history(&mut self) {
        assert_eq!(self.state.phase, Phase::Running);
        self.steps.clear();
        self.reopened = false;
        self.undo_boundary = None;
    }
    pub fn simulate_untimed(&mut self) -> Vec<Vec<Condition>> {
        let rows = self.state.participants.iter_mut();
        rows.map(|p| {
            let untimed = p.conditions.iter().map(|c| c.name().into()).collect();
            std::mem::replace(&mut p.conditions, untimed)
        })
        .collect()
    }
    pub fn simulate_conditions(&mut self, conditions: Vec<Vec<Condition>>) {
        for (p, conditions) in self.state.participants.iter_mut().zip(conditions) {
            p.conditions = conditions;
        }
    }
    pub fn simulate_rename(&mut self, name: &str, to: &str) {
        let mut rows = self.state.participants.iter_mut();
        let row = rows.find(|p| p.name == name);
        row.expect("participant in this run").name = to.to_owned();
        self.count_step();
    }
    fn simulated_player(&self, name: &str) -> (usize, &Participant, u64, i64) {
        let (index, participant) = self
            .rows()
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
            .expect("participant in this run");
        let (_, character) = remote_identity(participant).expect("D&D Beyond participant");
        let max_hp = participant.max_hp.unwrap_or(1);
        (
            index,
            participant,
            character.parse().expect("numeric ID"),
            max_hp,
        )
    }

    pub fn simulate_read(&mut self, name: &str, more_damage: i64) {
        let (index, participant, character, max_hp) = self.simulated_player(name);
        let damage = participant
            .combat_values
            .get("hp")
            .and_then(|hp| hp["removedHitPoints"].as_i64())
            .unwrap_or(0);
        let sync = self.sync_editor(index).expect("a running sync");
        sync.stop_simulating();
        sync.simulate_read(character, max_hp, damage + more_damage);
    }
    #[cfg(test)]
    fn stop_simulating_sync(&mut self) {
        self.syncs
            .values_mut()
            .for_each(crate::combat_sync::CombatSync::stop_simulating);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn log_len(&self) -> usize {
        self.state.log.len()
    }
    pub fn simulate_error(&mut self, message: &str) {
        self.error = (!message.is_empty()).then(|| message.to_owned());
    }
    pub fn simulate_sync_state(&mut self, name: &str, state: crate::combat_sync::SyncState) {
        let (index, participant, character, max_hp) = self.simulated_player(name);
        let damage = max_hp - participant.hp().unwrap_or(max_hp);
        self.syncs.insert(
            index,
            crate::combat_sync::CombatSync::simulated_state(state, character, max_hp, damage),
        );
    }
    pub fn simulate_sync_conflict(&mut self, name: &str) {
        self.simulate_sync_state(name, crate::combat_sync::SyncState::Conflict);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Uuid,
    participants: Vec<(Participant, i64)>,
) -> Result<(), String> {
    write_in_progress_run_with(
        campaign,
        directory,
        name,
        source,
        participants,
        &format!("# {name}\n\nPhases and completion are resolved manually."),
    )
}

#[cfg(any(test, feature = "test-support"))]
fn fixture_run_id(campaign: Uuid, directory: &Path, name: &str) -> Result<Uuid, String> {
    let id = splat::character::stable_id(&format!("visual:run:{campaign}:{name}"));
    if directory.join(format!("{id}.json")).exists() {
        return Err(format!(
            "The fixture has two runs named {name:?} in one campaign. Give each run its own name."
        ));
    }
    Ok(id)
}

#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run_with(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Uuid,
    participants: Vec<(Participant, i64)>,
    details: &str,
) -> Result<(), String> {
    write_in_progress_run_marked(
        campaign,
        directory,
        name,
        source,
        participants,
        details,
        &[],
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run_marked(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Uuid,
    participants: Vec<(Participant, i64)>,
    details: &str,
    marks: &[(usize, &str)],
) -> Result<(), String> {
    let (participants, initiatives): (Vec<_>, Vec<_>) = participants.into_iter().unzip();
    let mut run = Run::new(source, name.into(), participants, details.to_owned())?;
    run.id = fixture_run_id(campaign, directory, name)?;
    run.set_inspiration(Some(Inspiration::Reroll));
    run.fixture_state().random = Random::seeded(20_260_101);
    for (index, total) in initiatives.into_iter().enumerate() {
        run.apply(Command::Initiative(index, Some(total)))?;
    }
    run.apply(Command::Begin)?;
    for (index, words) in marks {
        run.fixture_state()
            .participants
            .get_mut(*index)
            .ok_or("Participant is missing.")?
            .conditions
            .push(Condition::Label((*words).to_owned()));
    }
    let first = run.state().order[0];
    run.apply(Command::Note(first, "Holding the bridge.".into()))?;
    run.apply(Command::Next)?;
    let enemy = run.state().order[run.state().cursor];
    run.apply(Command::Damage(enemy, 9))?;
    run.apply(Command::Condition(enemy, "Prone".into()))?;
    run.apply(Command::Next)?;
    let caster = run.state().order[run.state().cursor];
    run.apply(Command::Concentration(caster, true))?;
    for _ in 0..run.state().order.len() {
        run.apply(Command::Next)?;
    }
    run.configure_storage(campaign, directory, Initiative::default())
}

#[cfg(any(test, feature = "test-support"))]
pub fn write_ended_run(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Uuid,
    outcome: &str,
    participant: Participant,
) -> Result<crate::timeline::RunFact, String> {
    write_ended_run_with(
        campaign,
        directory,
        name,
        source,
        outcome,
        vec![participant],
        &format!("# {name}"),
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn write_ended_run_with(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Uuid,
    outcome: &str,
    participants: Vec<Participant>,
    details: &str,
) -> Result<crate::timeline::RunFact, String> {
    let count = participants.len();
    let mut run = Run::new(source, name.into(), participants, details.to_owned())?;
    run.id = fixture_run_id(campaign, directory, name)?;
    run.fixture_state().random = Random::seeded(20_260_101);
    for index in 0..count {
        run.apply(Command::Initiative(index, Some(10 + index as i64)))?;
    }
    run.apply(Command::Begin)?;
    run.apply(Command::End(outcome.into()))?;
    run.configure_storage(campaign, directory, Initiative::default())?;
    Ok(run.timeline_fact())
}

fn display(value: Option<i64>) -> String {
    value.map_or_else(|| "?".into(), |n| n.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    #[test]
    fn integrity_d11_a_missing_run_folder_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let error = Run::list(&gone, Uuid::nil()).err().unwrap();
        // R41 (round 30 G157): a folder that is not there is a warning, in a sentence that
        // names it and what the DM can do; the lists say "cannot find", not "cannot read".
        assert_eq!(error, RunFolderFault::Missing(gone.clone()));
        assert_eq!(
            error.message(),
            format!(
                "Splat cannot find the run folder {}. It may have been moved or renamed. Choose its new place, or put it back.",
                gone.display()
            )
        );
        assert_eq!(
            error.severity(),
            crate::design::outcome::Severity::NeedsFixing
        );
        assert!(
            error
                .list_words(false)
                .starts_with("Splat cannot find the run folder")
        );
        assert!(
            error
                .list_words(true)
                .starts_with("Splat cannot find the run folder")
        );
        // A path whose parent is a file cannot be read: an error, with plain words for its
        // cause and no system text.
        #[cfg(unix)]
        {
            let file = dir.path().join("a file");
            fs::write(&file, "").unwrap();
            let error = Run::list(&file.join("runs"), Uuid::nil()).err().unwrap();
            assert_eq!(
                error.severity(),
                crate::design::outcome::Severity::CannotRead
            );
            assert!(
                error
                    .message()
                    .starts_with("Splat cannot read the run folder ")
            );
            assert!(!error.message().contains("os error"), "{}", error.message());
            assert!(
                error
                    .message()
                    .contains(": A folder in its path is a file."),
                "folder-is-file: {}",
                error.message()
            );
            assert!(
                error
                    .list_words(false)
                    .starts_with("Splat cannot read the run folder")
            );
        }
    }

    #[test]
    fn integrity_d23_renamed_runs_are_found_and_duplicates_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let renamed = dir.path().join("Bridge fight.json");
        fs::rename(run.path().unwrap(), &renamed).unwrap();
        assert_eq!(find_run(dir.path(), campaign, run.id).unwrap(), renamed);
        fs::copy(&renamed, dir.path().join("conflict.json")).unwrap();
        let error = find_run(dir.path(), campaign, run.id).unwrap_err();
        assert!(error.contains("Bridge fight.json") && error.contains("conflict.json"));
        let rows = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|row| row.label.contains("Duplicate identity"))
        );
    }

    #[test]
    fn integrity_d25_a_moved_campaign_is_never_created_again() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = dir.path().join("Campaign");
        fs::create_dir_all(&campaign).unwrap();
        let mut run = started();
        run.configure_storage(
            Uuid::new_v4(),
            &campaign.join("Runs"),
            Initiative::default(),
        )
        .unwrap();
        fs::rename(&campaign, dir.path().join("Moved campaign")).unwrap();
        run.play(Command::Damage(0, 1));
        assert!(run.save().unwrap_err().contains("folder is gone"));
        assert!(!campaign.exists());
        assert!(run.needs_save());
    }

    #[test]
    fn integrity_d25_an_external_run_folder_still_checks_the_campaign() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = dir.path().join("Campaign");
        fs::create_dir_all(&campaign).unwrap();
        let mut run = started();
        run.configure_storage(
            Uuid::new_v4(),
            &dir.path().join("External runs"),
            Initiative::default(),
        )
        .unwrap();
        run.guard_campaign(&campaign);
        fs::rename(&campaign, dir.path().join("Moved campaign")).unwrap();
        run.play(Command::Damage(0, 1));
        assert!(run.save().is_err());
        assert!(!campaign.exists());
    }
    use crate::combat_sync::SyncState;
    fn creature() -> Entry {
        Entry::parse("monster.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Guard\nsplat_creature: {{type: humanoid, hit_points_text: '20 (3d8 + 7)'}}\nsplat_stats:\n  max_hp: {{value: 20}}\n  armor_class: {{value: 16}}\n  initiative: {{value: 2}}\nsplat_initial:\n  hp: 17\n  temporary_hp: 3\n  conditions: [Poisoned]\n  death_saves: {{successes: 1, failures: 0}}\n", Uuid::new_v4()), "\n## Actions\nSpear attack.\n").expect("schema-2 fixture")).unwrap()
    }
    /// Round 28 (R, step 2): a step's footer result is owned by its step of this run. A new
    /// step's result is newer; Undo ends it and the step before shows its own result, with its
    /// own order, again; with no step left there is none.
    #[test]
    fn a_steps_footer_result_belongs_to_its_step() {
        let mut run = started();
        assert_eq!(run.undo_label(), "Undo: start round 1");
        run.play(Command::Damage(0, 1));
        assert_eq!(run.undo_label(), "Undo: 1 damage to Guard 1");
        let a = run
            .newest_step_result()
            .map(|shown| shown.order_for_caller_test());
        run.play(Command::Damage(1, 7));
        assert_eq!(run.undo_label(), "Undo: 7 damage to Guard 2");
        let b = run
            .newest_step_result()
            .map(|shown| shown.order_for_caller_test());
        assert!(
            a.is_some() && b.is_some() && a != b,
            "iter-28-R-steps: {a:?} {b:?}"
        );
        run.undo();
        assert_eq!(run.undo_label(), "Undo: 1 damage to Guard 1");
        assert_eq!(
            run.newest_step_result()
                .map(|shown| shown.order_for_caller_test()),
            a,
            "iter-28-R-steps: Undo of B shows A's own result"
        );
        while !run.steps.is_empty() {
            run.undo();
        }
        assert!(
            run.step_results().is_empty(),
            "iter-28-R-steps: every undone step's result ends"
        );
    }

    /// Give row `row` a field of its stat block in every state of the run, its Undo steps too,
    /// such as `splat_stats` `save_constitution` or `splat_creature` `resistances_text`.
    pub(super) fn with_field(run: &mut Run, row: usize, group: &str, key: &str, value: Value) {
        for state in run.fixture_states() {
            let Some(p) = state.participants.get_mut(row) else {
                continue;
            };
            let mut entry = (*p.definition).clone();
            if !entry.fields.contains_key(group) {
                entry
                    .fields
                    .insert(group.into(), Value::Mapping(Mapping::new()));
            }
            entry
                .fields
                .get_mut(group)
                .and_then(Value::as_mapping_mut)
                .expect("a group of fields")
                .insert(key.into(), value.clone());
            p.definition = Arc::new(entry);
        }
    }
    fn guards() -> Vec<Participant> {
        let entry = creature();
        (0..3)
            .map(|i| {
                Participant::new(
                    format!("slot{i}"),
                    "enemies".into(),
                    entry.clone(),
                    &Mapping::new(),
                    true,
                )
                .unwrap()
            })
            .collect()
    }

    pub(super) fn run() -> Run {
        Run::new(Uuid::new_v4(), "Ambush".into(), guards(), "DM notes".into()).unwrap()
    }

    #[test]
    fn dialog_moves_preserve_unanswered_reviews() {
        use DialogMove::*;
        let stop = || {
            Stop(crate::combat_sync::StopSync {
                changes: vec!["Guard".into()],
                ..Default::default()
            })
        };
        // The top dialog after End, Stop, Close, Back and an answer to Stop.
        // Lowercase means Close is covering that dialog.
        for (start, expected) in [
            ('-', "ESC--"),
            ('E', "EEe-E"),
            ('S', "SSsS-"),
            ('C', "CCC-C"),
            ('e', "eeeEe"),
            ('s', "sssSs"),
        ] {
            let actual: String = [End, stop(), Close, Back, Answer]
                .into_iter()
                .map(|change| {
                    let mut run = run();
                    match start.to_ascii_uppercase() {
                        'E' => run.ask_end(),
                        'S' => run.move_dialog(stop()),
                        _ => {}
                    }
                    if start == 'C' || start.is_ascii_lowercase() {
                        run.ask_close();
                    }
                    run.move_dialog(change);
                    let close = run.closing();
                    let pending = run
                        .stopping()
                        .and_then(|review| review.changes.first())
                        .cloned();
                    if close {
                        run.back_to_fight();
                    }
                    match (close, run.ending(), pending.as_deref()) {
                        (false, false, None) => '-',
                        (true, false, None) => 'C',
                        (false, true, None) => 'E',
                        (true, true, None) => 'e',
                        (false, false, Some("Guard")) => 'S',
                        (true, false, Some("Guard")) => 's',
                        _ => '?',
                    }
                })
                .collect();
            assert_eq!(actual, expected, "dialog moves from {start}");
        }
    }

    #[test]
    fn commands_move_the_fight_without_a_page() {
        let mut fight = Run::new(Run::prepare(guards()).unwrap());
        let guard = &fight.state().participants[0];
        let hp = guard.hp().unwrap();
        let hit = guard.temporary_hp + 1;
        for command in [
            Command::Initiative(0, Some(20)),
            Command::Initiative(1, Some(15)),
            Command::Initiative(2, Some(10)),
            Command::Begin,
            Command::Damage(0, hit),
            Command::Next,
        ] {
            let step = fight.stage(command, Vec::new()).unwrap();
            fight.commit(step);
        }
        assert_eq!(
            (
                fight.state().participants[0].hp(),
                fight.state().cursor,
                fight.history().len()
            ),
            (Some(hp - 1), 1, 6),
            "damage and the new turn each have their own fight step"
        );

        // Undo preserves the step id for its cast. Redo gives it a new one.
        use super::fight::Travelled::{Redo, Undo};
        let undo = |step| {
            Some(Undo {
                step,
                unended: false,
            })
        };
        let redo = |previous, step, follow_turn| {
            Some(Redo {
                previous,
                step,
                follow_turn,
            })
        };
        for (to, effect, count, next) in [
            (Travel::Redo, None, 6, None),
            (Travel::Undo, undo(5), 5, Some(5)),
            (Travel::Undo, undo(4), 4, Some(4)),
            (Travel::Undo, undo(3), 3, Some(3)),
            (Travel::Redo, redo(3, 6, true), 4, Some(4)),
            (Travel::Redo, redo(4, 7, false), 5, Some(5)),
            (Travel::Redo, redo(5, 8, true), 6, None),
        ] {
            let result = fight.travelled(to);
            assert_eq!(
                (
                    result,
                    fight.history().len(),
                    fight.redo_step().map(|s| s.id)
                ),
                (effect, count, next),
                "travel through Begin, damage and Next"
            );
        }
        let end = fight.stage(Command::End("Won".into()), Vec::new()).unwrap();
        let step = fight.commit(end);
        let effect = fight.travelled(Travel::Undo);
        assert_eq!(
            (effect, fight.redo_step().is_some()),
            (
                Some(Undo {
                    step,
                    unended: true
                }),
                false
            ),
            "undo an ending without Redo"
        );
    }

    #[test]
    fn iter4_b_resumed_setup_blocks_unread_rows_and_rereads_only_the_changed_file() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: encounter\nsplat_name: Ambush\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n| Enemies | 1 | [[Guard]] | Scout | HP lots | Keep this row %% splat slot=slot0 %% |\n| Enemies | 1 | [[Guard]] | Captain | AC lots | Second fault %% splat slot=slot1 %% |\n"
        );
        fs::write(dir.path().join("Ambush.md"), &text).unwrap();
        let mut run = run();
        run.source = id;
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, &dir.path().join("Runs"), Initiative::default())
            .unwrap();
        let path = run.path().unwrap().to_path_buf();
        let mut restored = Run::open(&path, campaign).unwrap();
        restored.guard_campaign(dir.path());
        assert_eq!(restored.roster_faults.len(), 2);
        assert_eq!(restored.roster_faults[0].name, "Scout");
        assert_eq!(restored.roster_faults[1].name, "Captain");
        // FF1: each unread row's participant knows its own fault; a clean one has none.
        let marked =
            |run: &Run| ["slot0", "slot1", "slot2"].map(|key| run.roster_fault_line(key).is_some());
        assert_eq!(marked(&restored), [true, true, false]);
        assert_eq!(
            restored.roster_fault_line("slot0"),
            Some(restored.roster_faults[0].line)
        );
        for (index, total) in [20, 15, 10].into_iter().enumerate() {
            restored.play(Command::Initiative(index, Some(total)));
        }
        let state = serde_json::to_value(restored.state()).unwrap();
        assert!(restored.apply(Command::Begin).is_err());
        assert_eq!(serde_json::to_value(restored.state()).unwrap(), state);
        assert_eq!(
            fs::read_to_string(dir.path().join("Ambush.md")).unwrap(),
            text
        );
        // A moved or deleted source must not leave a stale fault on complete run snapshots.
        let source = dir.path().join("Ambush.md");
        let moved = dir.path().join("Moved.md");
        fs::rename(&source, &moved).unwrap();
        restored.refresh_roster_faults();
        assert!(
            restored.roster_faults.is_empty(),
            "a moved source clears stale faults"
        );
        assert_eq!(marked(&restored), [false; 3], "and their row marks");
        assert_eq!(serde_json::to_value(restored.state()).unwrap(), state);
        fs::rename(&moved, &source).unwrap();
        restored.refresh_roster_faults();
        assert_eq!(restored.roster_faults.len(), 2);
        fs::remove_file(&source).unwrap();
        restored.refresh_roster_faults();
        assert!(
            restored.roster_faults.is_empty(),
            "a deleted source clears stale faults"
        );
        assert_eq!(serde_json::to_value(restored.state()).unwrap(), state);
        fs::write(&source, &text).unwrap();
        restored.refresh_roster_faults();
        assert_eq!(restored.roster_faults.len(), 2);
        // Repair one fault: the other still blocks. No state or outside prose is overwritten.
        let partial = text.replace("HP lots", "HP +5");
        fs::write(dir.path().join("Ambush.md"), &partial).unwrap();
        assert!(restored.apply(Command::Begin).is_err());
        assert_eq!(restored.roster_faults.len(), 1);
        assert_eq!(
            marked(&restored),
            [false, true, false],
            "the repaired row is clean"
        );
        let repaired = format!(
            "{}\nOutside note stays.\n",
            partial.replace("AC lots", "AC +2")
        );
        fs::write(dir.path().join("Ambush.md"), &repaired).unwrap();
        restored.play(Command::Begin);
        assert_eq!(restored.state().phase, Phase::Running);
        assert_eq!(restored.state().participants.len(), 3);
        assert_eq!(
            fs::read_to_string(dir.path().join("Ambush.md")).unwrap(),
            repaired
        );
    }

    /// Most tests start with the same three guards in initiative order.
    pub(super) fn started() -> Run {
        let mut run = run();
        begin(&mut run);
        run
    }

    impl Run {
        pub(super) fn row(&self, index: usize) -> &Participant {
            &self.state().participants[index]
        }

        pub(super) fn fixture_row(&mut self, index: usize) -> &mut Participant {
            &mut self.fixture_state().participants[index]
        }

        #[track_caller]
        pub(super) fn last_log(&self) -> &String {
            self.state().log.last().unwrap()
        }

        /// Apply a step that must succeed. Report a refusal at the test's command.
        #[track_caller]
        pub(super) fn play(&mut self, command: Command) {
            self.apply(command).unwrap();
        }
    }

    fn begin(run: &mut Run) {
        for (index, total) in [20, 15, 10].into_iter().enumerate() {
            run.play(Command::Initiative(index, Some(total)));
        }
        run.play(Command::Begin);
    }
    /// The names of the run's Undo steps, oldest first.
    fn step_labels(run: &Run) -> Vec<&str> {
        run.steps.iter().map(|step| step.label.as_str()).collect()
    }

    #[test]
    fn remote_choice_undo_names_one_or_many_characters() {
        let mut run = run();
        let before = run.state().clone();
        run.fixture_row(0).set_hp(Some(8));
        run.reconcile_sync_history(&before, &[], &[0]);
        assert_eq!(run.undo_label(), "Undo: D&D Beyond HP for Guard 1");
        run.undo();
        assert_eq!(run.row(0).hp(), before.participants[0].hp());
        run.reconcile_sync_history(&before, &[], &[0, 1]);
        assert_eq!(run.undo_label(), "Undo: D&D Beyond values for 2 characters");
    }
    #[test]
    fn resolved_starting_state_is_independent_for_each_placement() {
        let mut entry = creature();
        let mut overrides = Mapping::new();
        overrides.insert("hp".into(), 5.into());
        let p =
            Participant::new("a".into(), "allies".into(), entry.clone(), &overrides, true).unwrap();
        assert_eq!(
            (p.hp(), p.max_hp, p.temporary_hp, p.armor_class),
            (Some(5), Some(20), 3, Some(16))
        );
        assert_eq!(p.conditions, vec!["Poisoned"]);
        assert_eq!(p.successes, 1);
        entry.fields.insert("splat_stats".into(), Value::Null);
        assert_eq!(p.definition.fields.stat("max_hp"), Some(20));
        let mut run = run();
        let before = run.row(1).hp();
        run.play(Command::Damage(0, 8));
        assert_eq!(run.row(0).hp(), Some(12));
        assert_eq!(run.row(1).hp(), before);
        assert_ne!(run.row(0).name, run.row(1).name);
        assert_ne!(run.row(0).key, run.row(1).key);
    }
    #[test]
    fn damage_uses_temporary_hp_healing_caps_and_undo_restores_state() {
        let mut run = run();
        run.play(Command::Damage(0, 8));
        assert_eq!((run.row(0).hp(), run.row(0).temporary_hp), (Some(12), 0));
        run.undo();
        assert_eq!((run.row(0).hp(), run.row(0).temporary_hp), (Some(17), 3));
        run.play(Command::Heal(0, 10));
        assert_eq!(run.row(0).hp(), Some(20));
        run.play(Command::TempHp(0, 9));
        run.play(Command::TempHp(0, 4));
        assert_eq!(run.row(0).temporary_hp, 4);
        run.play(Command::Damage(0, 30));
        assert_eq!(run.row(0).hp(), Some(0));
        assert!(run.row(0).present); // zero HP still needs a turn for death saves
        let log = run.state().log.clone();
        assert!(run.apply(Command::Damage(0, -1)).is_err());
        assert_eq!(run.state().log, log);
        assert_eq!(run.row(0).successes, 1); // no guessed death-save ruling
        // HP from 0 starts the death saves over, by a heal or a typed value; another row's
        // saves stay, and Undo puts the saves back with the HP.
        let max = run.row(0).max_hp;
        run.play(Command::DeathSaves(0, 1, 2));
        run.fixture_row(1).set_hp(Some(0));
        run.play(Command::DeathSaves(1, 2, 1));
        run.play(Command::Heal(0, 3));
        let saves = |run: &Run, i: usize| {
            let p = run.row(i);
            (p.hp(), p.successes, p.failures)
        };
        assert_eq!(saves(&run, 0), (Some(3), 0, 0));
        assert_eq!(saves(&run, 1), (Some(0), 2, 1));
        run.undo();
        assert_eq!(saves(&run, 0), (Some(0), 1, 2));
        run.play(Command::Health(0, Some(4), max));
        assert_eq!(saves(&run, 0), (Some(4), 0, 0));
    }
    #[test]
    fn turns_follow_the_fixed_schedule_through_presence_and_undo() {
        // Three moves can take the last row into round four. The fifth round is for Next up.
        let schedule: Vec<(u64, usize)> = (1..=5)
            .flat_map(|round| (0..3).map(move |row| (round, row)))
            .collect();
        let present = |mask: u8, row: usize| mask & (1 << row) != 0;
        let next_slot = |slot: usize, mask| {
            (slot + 1..schedule.len()).find(|&at| present(mask, schedule[at].1))
        };
        let expect_turn = |run: &Run, slot, mask, case: &str| {
            let (round, row) = schedule[slot];
            let current = present(mask, row).then_some(row);
            let next = next_slot(slot, mask)
                .map(|at| schedule[at].1)
                .filter(|&row| Some(row) != current);
            assert_eq!(
                (run.state().round, run.current(), run.next_up()),
                (round, current, next),
                "{case}, slot {slot}, presence {mask:03b}"
            );
        };
        for start in 0..3 {
            for first in 0b000..=0b111 {
                for second in 0b000..=0b111 {
                    let case = format!("start {start}, presence {first:03b}, {second:03b}, 111");
                    let mut run = started();
                    for _ in 0..start {
                        run.play(Command::Next);
                    }
                    let mut slot = start;
                    let mut previous = 0b111;
                    expect_turn(&run, slot, previous, &case);
                    for mask in [first, second, 0b111] {
                        for row in 0..3 {
                            let is_present = present(mask, row);
                            if is_present != present(previous, row) {
                                run.play(Command::Presence(row, is_present));
                            }
                        }
                        previous = mask;
                        expect_turn(&run, slot, mask, &case);
                        let steps = run.step_count();
                        if let Some(next) = next_slot(slot, mask) {
                            assert_eq!(run.apply(Command::Next), Ok(()), "{case}");
                            expect_turn(&run, next, mask, &case);
                            run.undo();
                            assert_eq!(run.step_count(), steps, "Undo, {case}");
                            expect_turn(&run, slot, mask, &case);

                            assert_eq!(run.apply(Command::Next), Ok(()), "replay, {case}");
                            slot = next;
                        } else {
                            assert_eq!(
                                run.apply(Command::Next),
                                Err(NOBODY_PRESENT.into()),
                                "{case}"
                            );
                            assert_eq!(run.step_count(), steps, "refused Next, {case}");
                        }
                        expect_turn(&run, slot, mask, &case);
                    }
                }
            }
        }
    }
    #[test]
    fn a_dice_roll_stays_in_the_log_and_is_not_an_undo_step() {
        let mut run = started();
        let health = |run: &Run| {
            let p = run.row(0);
            (p.hp(), p.temporary_hp)
        };
        let whole = health(&run);
        run.play(Command::Damage(0, 3));
        assert_ne!(health(&run), whole);
        let label = run.undo_label();
        let steps = run.step_count();
        run.fixture_state().random = Random::controlled([4, 5]);
        run.roll_dice("1d6").unwrap();
        let line = run.state().log.last().cloned().unwrap();
        assert!(
            line.starts_with("DM roll 1d6:") && line.ends_with("= 4."),
            "{line}"
        );
        // The roll is not a step: Undo still names the damage.
        assert_eq!(run.step_count(), steps);
        assert_eq!(run.undo_label(), label);
        run.undo();
        assert_eq!(health(&run), whole, "U takes back the damage");
        assert!(run.state().log.contains(&line), "the roll stays in the Log");
        // The dice go on, so the next roll is not the same one again.
        run.roll_dice("1d6").unwrap();
        assert!(run.last_log().ends_with("= 5."));
        // Other commands keep their Undo.
        run.play(Command::Heal(0, 1));
        assert_eq!(
            run.undo_label(),
            format!("Undo: 1 healing to {}", run.row(0).name)
        );
        // A bad expression changes nothing.
        let log = run.log_len();
        assert!(run.roll_dice("1d").is_err());
        assert_eq!(run.log_len(), log);
    }
    #[test]
    fn initiative_requires_input_preserves_dm_ties_and_rolls_use_supplied_bonus_once() {
        let mut run = run();
        // Up to three names, then a count.
        let names = names(&run, 0..run.participant_count());
        assert_eq!(
            run.apply(Command::Begin).unwrap_err(),
            format!(
                "{}, {} and {} need initiative.",
                names[0], names[1], names[2]
            )
        );
        assert_eq!(
            splat_campaign::encounter_run::some_names(&["A", "B", "C", "D", "E"]),
            "A, B, C and 2 more"
        );
        run.fixture_state().random = Random::controlled([12]);
        run.play(Command::RollInitiative(0));
        assert_eq!(run.row(0).initiative, Some(14));
        run.undo();
        run.play(Command::RollInitiative(0));
        assert_eq!(run.row(0).initiative, Some(14));
        run.play(Command::Initiative(1, Some(14)));
        run.play(Command::Initiative(2, Some(5)));
        run.play(Command::Move(1, 0));
        assert!(run.apply(Command::Move(0, 2)).is_err());
        run.play(Command::Begin);
        assert_eq!(run.current(), Some(1));
        assert!(run.apply(Command::RollInitiative(0)).is_err());
        // In combat a total can be corrected, and never taken away.
        assert!(run.apply(Command::Initiative(0, None)).is_err());
    }
    #[test]
    fn missing_or_inconsistent_health_requires_dm_input() {
        let mut run = run();
        run.fixture_row(0).max_hp = None;
        for i in 0..3 {
            run.play(Command::Initiative(i, Some(10)));
        }
        // The refusal names who is not ready, not a count.
        let name = run.row(0).name.clone();
        assert_eq!(
            run.apply(Command::Begin).unwrap_err(),
            format!("{name} needs valid HP.")
        );
        assert_eq!(run.setup_blocked(), Some(format!("{name} needs valid HP.")));
        assert!(run.apply(Command::Health(0, Some(21), Some(20))).is_err());
        let key = run.row(0).key.clone();
        run.page.focus = None;
        run.page.beside(true, false, false);
        run.heal_fields.insert(key.clone(), "2".into());
        run.heal_in_setup(&key);
        let amount = run.heal_fields.get(&key).map(String::as_str);
        assert_eq!(
            (amount, run.page.focus.as_ref()),
            (Some("2"), None),
            "refused heal keeps amount and focus"
        );
        // Someone absent needs neither HP nor initiative to begin; they are set on arrival.
        let mut absent = self::run();
        absent.fixture_row(0).set_hp(None);
        absent.fixture_row(0).max_hp = None;
        for i in 1..3 {
            absent.play(Command::Initiative(i, Some(10)));
        }
        absent.play(Command::Presence(0, false));
        assert_eq!(absent.setup_blocked(), None);
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut absent, dir.path());
        absent.play(Command::Begin);
        // What Begin allowed saves and reads again (one rule: `State::unfit_for_combat`).
        let mut absent = close_and_reopen(&mut absent, campaign);
        let absent_name = absent.row(0).name.clone();
        assert_eq!(
            absent.apply(Command::Presence(0, true)).unwrap_err(),
            format!("{absent_name} needs valid HP. {SET_HP_FIRST}"),
            "someone arrives with valid HP"
        );
        // Correct's two controls each send one value, with the other as it stands.
        absent.play(Command::Health(0, Some(9), None));
        absent.play(Command::Health(0, Some(9), Some(20)));
        absent.play(Command::Presence(0, true));
        absent.fixture_row(0).temporary_hp = 0;
        absent.play(Command::Damage(0, 1));
        // Undo goes back to the arrival without HP.
        assert_eq!(absent.row(0).hp(), Some(8));
        for _ in 0..4 {
            absent.undo();
        }
        assert_eq!(absent.row(0).hp(), None);
        assert!(!absent.row(0).present);
        assert_eq!(absent.state().phase, Phase::Running);
        run.play(Command::Health(0, Some(17), Some(20)));
        run.play(Command::Begin);
        assert!(run.apply(Command::Health(0, None, Some(20))).is_err());
    }
    #[test]
    fn conditions_concentration_notes_and_manual_ending_can_be_undone() {
        let mut run = started();
        run.play(Command::Condition(0, "Prone".into()));
        assert!(run.apply(Command::Condition(0, "prone".into())).is_err());
        run.play(Command::Concentration(0, true));
        run.play(Command::Note(0, "Used a spell slot".into()));
        run.play(Command::DeathSaves(0, 2, 1));
        assert!(run.row(0).concentrates());
        assert!(run.row(0).notes.contains("spell slot"));
        run.play(Command::RemoveCondition(0, 1));
        assert_eq!(run.row(0).conditions, vec!["Poisoned"]);
        assert!(
            run.apply(Command::Continue).is_err(),
            "a live fight has no ending to take away"
        );
        run.play(Command::End("Enemies fled".into()));
        assert!(matches!(run.state().phase, Phase::Ended { .. }));
        assert!(run.last_log().ends_with("Outcome: Enemies fled."));
        assert!(run.apply(Command::Damage(0, 2)).is_err());
        run.undo();
        assert_eq!(run.state().phase, Phase::Running);
        run.play(Command::Next);

        // F2: words with a time at their end are one entry with its count; an official
        // condition already on the row changes its time and adds nothing.
        let mut run = super::tests::run();
        begin(&mut run);
        let names = names(&run, 0..run.participant_count());
        run.play(Command::Condition(0, "poisoned 2 rounds".into()));
        assert_eq!(
            run.undo_label(),
            format!("Undo: add effect Poisoned on {}", names[0])
        );
        assert_eq!(run.row(0).conditions, vec!["Poisoned 2"]);
        for words in [
            "Wis save DC 15 (Hold Person) on its turn",
            "Fire Breath recharge 5-6",
        ] {
            run.play(Command::Condition(1, words.into()));
        }
        // FK11 (iter-29 G22): words with no time are an effect too: one Undo form,
        // `add effect <words>`. An official condition stays `add <condition>`.
        run.play(Command::Condition(0, "Wreathed in the cinders".into()));
        assert_eq!(
            run.undo_label(),
            format!("Undo: add effect Wreathed in the cinders on {}", names[0])
        );
        run.undo();
        run.play(Command::Condition(0, "Prone".into()));
        assert_eq!(run.undo_label(), format!("Undo: add Prone on {}", names[0]));
        run.undo();
        run.play(Command::Condition(2, "Legendary actions 3 uses".into()));
        let reminders = |run: &Run| run.turn_reminders().map(|(whole, ..)| whole);
        assert_eq!(reminders(&run).as_deref(), Some("Poisoned 2"));
        // The count goes down when its participant's turn ends, in the step of Next turn, and
        // Undo of that step gives it back.
        run.play(Command::Next);
        assert_eq!(run.row(0).conditions, vec!["Poisoned · last round"]);
        // A recharge and uses give no reminder.
        assert_eq!(
            reminders(&run).as_deref(),
            Some("Wis save DC 15 (Hold Person)")
        );
        run.undo();
        assert_eq!(run.row(0).conditions, vec!["Poisoned 2"]);
        run.play(Command::Next);
        // An absent participant's count does not go down: its turn does not come.
        run.play(Command::Presence(0, false));
        for _ in 0..2 {
            run.play(Command::Next);
        }
        assert_eq!(run.current(), Some(1));
        assert_eq!(run.row(0).conditions, vec!["Poisoned · last round"]);
        run.play(Command::Presence(0, true));
        for _ in 0..3 {
            run.play(Command::Next);
        }
        // At 0 it says so, in the row and the Log, and Splat removes nothing.
        assert_eq!(run.row(0).conditions, vec!["Poisoned · time is up"]);
        let up = format!("{}: Poisoned · time is up.", names[0]);
        assert_eq!(
            run.state().log.iter().filter(|line| **line == up).count(),
            1
        );
        // A use is spent in one step; at none left a spend is refused, and a refill gives
        // every use back.
        for (command, left, label) in [
            (Command::Spend(2, 1), "2 of 3", "spend"),
            (Command::Spend(2, 1), "1 of 3", "spend"),
            (Command::Spend(2, 1), "0 of 3", "spend"),
            (Command::Refill(2, 1), "3 of 3", "refill"),
        ] {
            if label == "refill" {
                assert_eq!(
                    run.apply(Command::Spend(2, 1)),
                    Err(
                        "No use of Legendary actions is left. Refill it to give the uses back."
                            .into()
                    )
                );
            }
            run.apply(command).unwrap();
            assert_eq!(
                run.row(2).conditions,
                vec!["Poisoned".to_owned(), format!("Legendary actions {left}")]
            );
            assert_eq!(
                run.undo_label(),
                format!("Undo: {label} Legendary actions on {}", names[2])
            );
        }
        // A ready recharge is marked spent; a spent one rolls on the run's dice.
        let rolling::RowMenu::Sections(sections) = run.row_menu(1) else {
            panic!("no question is pending");
        };
        let (_, mark_spent) = sections
            .into_iter()
            .flat_map(|(_, items)| items)
            .find(|(words, _)| words == "Mark Fire Breath spent")
            .expect("the ready counter offers Mark spent");
        run.play(Command::Recharge(1, 2));
        // The same slot now rolls dice. A pending press still means Mark spent.
        let steps = run.step_count();
        mark_spent.press(&mut run);
        assert_eq!(run.step_count(), steps, "a stale press must not roll a die");
        assert_eq!(run.undo_label(), "Undo: Fire Breath spent");
        assert_eq!(run.row(1).conditions[2], "Fire Breath spent");
        run.play(Command::Recharge(1, 2));
        assert_eq!(
            run.undo_label(),
            format!("Undo: recharge roll for {}", names[1])
        );
        assert!(run.last_log().contains(": Fire Breath: Rolled "));
        // X4: the roll is one result, its die in the dock and its words in the footer. Undo,
        // the next act and a roll of the dice field each end both.
        // X4, review of PR 292: the total's accessible name and hover name the participant and
        // the effect.
        let (die, hover, name) = run.dock_roll().expect("the recharge's die");
        let words = format!("Rolled {die} for {}: Fire Breath", names[1]);
        assert_eq!(name, words);
        assert!(hover.starts_with(&format!("{words} ")), "{hover}");
        assert!(
            run.recharge_result()
                .is_some_and(|recharged| recharged.words == hover)
        );
        run.undo();
        assert!(run.dock_roll().is_none());
        run.play(Command::Recharge(1, 2));
        assert!(run.recharge_result().is_some());
        run.roll_dice("1d1+3").unwrap();
        assert_eq!(
            run.dock_roll().map(|(total, _, name)| (total, name)),
            Some((4, "Rolled 4".to_owned()))
        );
        assert!(
            run.apply(Command::Spend(1, 2)).is_err(),
            "a recharge has no uses"
        );
        // Act A, an unrelated act B, then Undo of both: A's effect goes with its own step.
        run.play(Command::RemoveCondition(0, 0));
        assert_eq!(
            run.undo_label(),
            format!("Undo: remove Poisoned from {}", names[0])
        );
        run.play(Command::Damage(2, 1));
        run.undo();
        assert!(run.row(0).conditions.is_empty());
        run.undo();
        assert_eq!(run.row(0).conditions, vec!["Poisoned · time is up"]);
        assert_eq!(
            run.undo_label(),
            format!("Undo: recharge roll for {}", names[1])
        );
        // T17.6, #1138: each hit on a row marked Conc gives it one more save, its DC 10, or
        // half the damage if that is more, and at most 30. The saves are made oldest first,
        // and Undo of a hit takes its save back.
        run.play(Command::Concentration(2, true));
        assert_eq!(run.conc_save_dc(2), None);
        run.play(Command::TempHp(2, 100));
        for (damage, dc) in [(5, 10), (30, 15), (80, 30)] {
            run.play(Command::Damage(2, damage));
            assert_eq!(run.row(2).conc_saves().last(), Some(&dc), "{damage}");
            assert_eq!(run.conc_save_dc(1), None, "only the row that took it");
        }
        assert_eq!(run.row(2).conc_saves(), [10, 15, 30]);
        assert_eq!(run.conc_save_dc(2), Some(10), "the oldest save first");
        assert_eq!(run.state().conc_saves_after(2), 2);
        assert!(
            run.row_menu_sections(2)
                .iter()
                .any(|(heading, _)| heading == "Concentration save, DC 10, 2 more due after it"),
            "the menu says how many more are due"
        );
        run.undo();
        assert_eq!(run.row(2).conc_saves(), [10, 15], "Undo of a hit");
        run.play(Command::Damage(2, 80));
        for next in [15, 30] {
            run.play(Command::ConcSave(2, true));
            assert_eq!(run.conc_save_dc(2), Some(next), "in order");
        }
        // The save belongs to its row: another row's step does not end it.
        run.play(Command::Note(1, "Next step".into()));
        assert_eq!(run.conc_save_dc(2), Some(30), "another row's step keeps it");
        // The damage dealt, not the HP it could take: 40 against 17 HP and 3 temporary HP is
        // DC 20. A correction is not damage, whatever the row's name says (review of PR 276).
        run.play(Command::Concentration(1, true));
        run.play(Command::Damage(1, 40));
        assert_eq!(run.conc_save_dc(1), Some(20));
        // Two casters hit: recording one save leaves the other's DC, and Undo of the record
        // puts its DC back. New damage replaces a DC; the end of concentration ends it.
        assert_eq!(run.conc_save_dc(2), Some(30));
        run.play(Command::ConcSave(1, true));
        assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (None, Some(30)));
        assert!(
            run.apply(Command::ConcSave(1, true)).is_err(),
            "no save is due"
        );
        run.undo();
        assert_eq!(
            (run.conc_save_dc(1), run.conc_save_dc(2)),
            (Some(20), Some(30))
        );
        // The DC rolls the save with the creature's Constitution save bonus, from the row menu
        // or the mark, and records it by the DC through the same step, with Undo. A row whose
        // stat block gives no bonus offers only the record.
        let menu = |run: &Run, row| -> Vec<String> {
            run.row_menu_sections(row)
                .into_iter()
                .filter(|(heading, _)| heading.starts_with("Concentration save"))
                .flat_map(|(_, items)| items.into_iter().map(|(words, _)| words))
                .collect()
        };
        assert_eq!(
            menu(&run, 1),
            ["Save made", "Save failed: concentration ends"]
        );
        let mut stat = Mapping::new();
        stat.insert("value".into(), 3.into());
        with_field(
            &mut run,
            1,
            "splat_stats",
            "save_constitution",
            Value::Mapping(stat),
        );
        assert_eq!(menu(&run, 1)[0], "Roll the save (+3)");
        let log = run.log_len();
        run.fixture_state().random = Random::controlled([16]);
        run.row_choice(1, rolling::RowChoice::ConcRoll);
        assert!(
            !run.row(1).concentrates(),
            "19 is short of DC 20, so concentration ends: {:?}",
            &run.state().log[log..]
        );
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration save failed for {}", names[1])
        );
        run.undo();
        let log = run.log_len();
        run.fixture_state().random = Random::controlled([17]);
        run.row_choice(1, rolling::RowChoice::ConcRoll);
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration save made for {}", names[1])
        );
        assert!(
            run.state().log[log..]
                .iter()
                .any(|line| line.contains("Constitution save")),
            "the second roll is in the Log: {:?}",
            &run.state().log[log..]
        );
        assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (None, Some(30)));
        run.undo();
        assert_eq!(
            (run.conc_save_dc(1), run.conc_save_dc(2)),
            (Some(20), Some(30))
        );
        run.play(Command::Damage(2, 24));
        assert_eq!(
            (run.conc_save_dc(2), run.state().conc_saves_after(2)),
            (Some(30), 1),
            "new damage, a new save after the one owed"
        );
        run.play(Command::ConcSave(2, false));
        assert!(!run.row(2).concentrates());
        assert!(
            run.row(2).conc_saves().is_empty(),
            "a failed save ends the saves owed"
        );
        assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (Some(20), None));
        run.play(Command::Concentration(1, false));
        assert_eq!(run.conc_save_dc(1), None);
        assert!(
            run.row(1).conc_saves().is_empty(),
            "the end of concentration ends the saves owed"
        );
        run.fixture_row(0).name = "Guard damage bearer".into();
        run.play(Command::Concentration(0, true));
        let max = run.row(0).max_hp;
        run.play(Command::Health(0, Some(5), max));
        assert_eq!(run.conc_save_dc(0), None);
    }

    /// An effect's clock says whose turn moves it; a count at an initiative reminds when the
    /// turn passes it; a creature's stat block gives its counters, which come back and roll at
    /// the start of its turn. Undo of the turn takes all of it back.
    #[test]
    fn a_turn_moves_each_effect_by_its_clock() {
        let mut drake = creature();
        drake.body = "## Actions\n\n**Fire Breath (Recharge 6).** Dexterity Saving Throw: DC 13.\n\n## Legendary Actions\n\nLegendary Action Uses: 2. After another creature’s turn, the drake can expend a use.\n".into();
        // Row 1 casts Fly from two list lines: two allowances, two counters.
        let mut mage = creature();
        mage.body = "## Actions\n\nSpellcasting. The mage casts one of the following spells:\n\n2/Day Each: Fly (self only)\\\n1/Day Each: Fly, Shield\n".into();
        let participants = [drake, mage, creature()]
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                Participant::new(
                    format!("slot{i}"),
                    "enemies".into(),
                    entry,
                    &Mapping::new(),
                    true,
                )
                .unwrap()
            })
            .collect();
        let mut run =
            Run::new(Uuid::new_v4(), "Ambush".into(), participants, String::new()).unwrap();
        assert_eq!(
            run.row(0).conditions,
            vec!["Poisoned", "Legendary actions 2 of 2", "Fire Breath ready"],
            "the stat block's counters"
        );
        begin(&mut run);
        // Row 2 joined late and has no initiative yet: it acts last.
        run.fixture_row(2).initiative = None;
        let names = names(&run, 0..run.participant_count());
        // Row 2 is held by row 1's spell (15): it goes down at the start of row 1's turn.
        run.play(Command::Condition(
            2,
            format!("Hold Person 2 rounds, start of {}’s turn", names[1]),
        ));
        let timed = run.simulate_untimed();
        assert_eq!(run.row(2).conditions[1], "Hold Person", "hide the clock");
        run.simulate_conditions(timed);
        assert_eq!(
            run.apply(Command::Condition(
                2,
                "Bless 2 rounds, end of Nobody’s turn".into()
            )),
            Err("No one in this fight is named Nobody.".into())
        );
        run.play(Command::Condition(0, "Lair action at 12".into()));
        run.play(Command::Condition(0, "Rally at 25".into()));
        run.play(Command::Spend(0, 1));
        run.play(Command::Recharge(0, 2));
        let counters = |run: &Run| run.row(0).conditions[1..3].to_vec();
        assert_eq!(
            counters(&run),
            vec!["Legendary actions 1 of 2", "Fire Breath spent"]
        );
        run.play(Command::Next);
        let last = |run: &Run| run.state().log.last().cloned().unwrap_or_default();
        assert!(
            last(&run).ends_with("’s turn."),
            "from 20 to 15 passes no count: {}",
            last(&run)
        );
        assert_eq!(run.row(2).conditions[1], "Hold Person · last round");
        assert_eq!(
            run.turn_reminders().map(|(whole, ..)| whole).as_deref(),
            Some(format!("{}: Hold Person · last round", names[2]).as_str()),
            "the caster's turn reminds of the count it moves"
        );
        // From 15 to the row with no initiative, at the end of the order, the turn passes 12.
        run.play(Command::Next);
        assert!(
            last(&run).ends_with("’s turn. Lair action at 12."),
            "the last row, with no initiative, passes 12: {}",
            last(&run)
        );
        // The start of the drake's turn: every use back, and the spent breath rolls.
        run.fixture_state().random = Random::controlled([6]);
        run.play(Command::Next);
        assert!(
            last(&run).ends_with(&format!(
                "{}: Fire Breath: Rolled 6 · ready again.",
                names[0]
            )),
            "{}",
            last(&run)
        );
        assert!(!last(&run).contains("Lair action"), "20 does not pass 12");
        assert!(
            last(&run).contains("’s turn. Rally at 25."),
            "a new round passes 25: {}",
            last(&run)
        );
        assert_eq!(
            counters(&run),
            vec!["Legendary actions 2 of 2", "Fire Breath ready"]
        );
        run.undo();
        assert_eq!(
            counters(&run),
            vec!["Legendary actions 1 of 2", "Fire Breath spent"]
        );
        // Undo puts back the dice with the state: the same turn again rolls the same number.
        run.play(Command::Next);
        assert!(
            last(&run).ends_with(&format!(
                "{}: Fire Breath: Rolled 6 · ready again.",
                names[0]
            )),
            "{}",
            last(&run)
        );
        // The next start of row 1's turn ends the hold's time; the drake's end does not move it.
        assert_eq!(run.row(2).conditions[1], "Hold Person · last round");
        run.play(Command::Next);
        assert_eq!(run.row(2).conditions[1], "Hold Person · time is up");
        run.play(Command::Recharge(0, 2));
        run.fixture_state().random = Random::controlled([1]);
        run.play(Command::Next);
        run.play(Command::Next);
        assert!(
            last(&run).ends_with(&format!(
                "{}: Fire Breath: Rolled 1 · still spent.",
                names[0]
            )),
            "a roll of 1 keeps it spent: {}",
            last(&run)
        );
        // A counter is its place in the stat block, not its name: `Fly 10 rounds` typed on
        // the row is a timer beside the spent counter, the file keeps both as they are, and
        // Undo of the timer leaves the spent use (then Undo of the spend gives it back).
        let fly = |run: &Run| run.row(1).conditions[1..].to_vec();
        assert_eq!(
            fly(&run),
            vec!["Fly 2 of 2", "Fly 1 of 1", "Shield 1 of 1"],
            "one spell on two lines"
        );
        run.play(Command::Spend(1, 1));
        run.play(Command::Condition(1, "Fly 10 rounds".into()));
        assert_eq!(
            run.undo_label(),
            format!("Undo: add effect Fly on {}", names[1])
        );
        assert_eq!(
            fly(&run),
            vec!["Fly 1 of 2", "Fly 1 of 1", "Shield 1 of 1", "Fly 10"],
            "the timer stands beside the counter"
        );
        let file = serde_json::to_string(run.row(1)).unwrap();
        let reopened: Participant = serde_json::from_str(&file).unwrap();
        assert_eq!(reopened.conditions, run.row(1).conditions);
        run.undo();
        assert_eq!(fly(&run), vec!["Fly 1 of 2", "Fly 1 of 1", "Shield 1 of 1"]);
        run.undo();
        assert_eq!(fly(&run)[0], "Fly 2 of 2");
    }

    #[test]
    fn iter_2_b_concentration_undo_names_the_recorded_direction() {
        let mut run = run();
        let name = run.row(0).name.clone();
        run.play(Command::Concentration(0, true));
        assert_eq!(
            run.undo_label(),
            format!("Undo: start concentration for {name}")
        );
        run.play(Command::Concentration(0, false));
        assert_eq!(
            run.undo_label(),
            format!("Undo: stop concentration for {name}")
        );
        run.undo();
        assert!(run.row(0).concentrates());
        run.undo();
        assert!(!run.row(0).concentrates());
    }
    #[test]
    fn saved_run_roundtrip_keeps_combat_state() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = run();
        // A name and notes with straight marks, and a note with the grouping phrase.
        run.fixture_row(2).name = "Ka'ar".into();
        let new_words = "Line 19: Hit Points “about twenty” was not read. Start with a number, such as 22 (4d8 + 4).";
        Arc::make_mut(&mut run.fixture_row(0).definition).flags =
            vec![splat::content::layout::Flag::unread(
                splat::content::layout::Field::HitPoints,
                19,
                "Hit Points",
                "about twenty",
                "Start with a number, such as 22 (4d8 + 4).",
            )];
        let mut sides = splat::content::sides::Sides::default();
        sides.set("Bridge watch", false);
        run.set_sides(sides.clone());
        begin(&mut run);
        run.play(Command::Damage(0, 5));
        run.play(Command::Next);
        run.play(Command::Note(0, "Wait until Bob's turn.".into()));
        let grouping = Grouping::Explicit.label().replace('’', "'");
        run.play(Command::Note(2, format!("Roll {grouping} next time.")));
        run.configure_storage(
            campaign,
            dir.path(),
            Initiative {
                grouping: Grouping::BySide,
                roster_ties: true,
            },
        )
        .unwrap();
        let path = run.storage.as_ref().unwrap().path.to_path_buf();
        let mut reopened = Run::open(&path, campaign).unwrap();
        assert!(
            reopened.state().sides == sides
                && reopened.initiative().grouping == Grouping::BySide
                && reopened.initiative().roster_ties,
            "the saved sides and initiative rules reopen"
        );
        // Lead ruling on PR 235: the run file is Splat's own state, so the log keeps every
        // line as shown, byte for byte, through two saves and loads: the generated curly
        // turn, and the straight marks the DM and the names typed.
        let expected = [
            "Round 1: Guard 2’s turn.".to_owned(),
            "Guard 1: DM note: Wait until Bob's turn.".to_owned(),
            format!("Ka'ar: DM note: Roll {grouping} next time."),
        ];
        for line in &expected {
            assert!(
                run.state().log.contains(line),
                "{line:?} in {:?}",
                run.state().log
            );
        }
        let stored = fs::read_to_string(&path).unwrap();
        assert!(stored.contains("Guard 2’s turn.") && stored.contains("Bob's turn."));
        assert!(!reopened.needs_save());
        // The steps end when the run closes.
        assert_eq!(reopened.undo_label(), "Undo");
        assert_eq!(reopened.empty_undo_reason(), UNDO_NOT_KEPT);
        let twice = close_and_reopen(&mut reopened, campaign);
        for read in [&reopened, &twice] {
            assert_eq!(
                serde_json::to_value(read.state()).unwrap(),
                serde_json::to_value(run.state()).unwrap()
            );
            for line in &expected {
                assert!(
                    read.state().log.contains(line),
                    "{line:?} in {:?}",
                    read.state().log
                );
            }
            let flags: Vec<_> = read
                .row(0)
                .definition
                .flags
                .iter()
                .map(|flag| flag.message.as_str())
                .collect();
            assert_eq!(flags, [new_words]);
        }
        reopened.play(Command::Next);
        reopened.save().unwrap();
        let again = Run::open(&path, campaign).unwrap();
        assert_eq!(again.current(), Some(2));
        // The checker and the editor each reject valid JSON with a broken turn order.
        let external = fs::read(&path).unwrap();
        let mut broken: serde_json::Value = serde_json::from_slice(&external).unwrap();
        for row in broken["state"]["participants"].as_array_mut().unwrap() {
            row["definition"]["flags"] = serde_json::json!([]);
        }
        broken["state"]["order"][1] = broken["state"]["order"][0].clone();
        let broken = serde_json::to_vec(&broken).unwrap();
        fs::write(&path, &broken).unwrap();
        let why = "Saved run state is invalid; its file has not been changed.";
        let file = path.file_name().unwrap().to_string_lossy();
        assert_eq!(
            Run::open(&path, campaign).err(),
            Some(format!("{file}: {why}")),
            "the reason names the file"
        );
        let (problems, count) = splat_campaign::folder_check::check(dir.path()).unwrap();
        assert_eq!(count, 0);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].ends_with(why), "{problems:?}");
        assert_eq!(fs::read(&path).unwrap(), broken);

        // #1138: a row owes concentration saves only while it concentrates, each DC from 10 to
        // 30 as the app writes them. A hand-edited queue outside that stops this file only.
        for (concentration, saves, spell, opens) in [
            (true, serde_json::json!([20, 10]), None, true),
            (true, serde_json::json!([15]), Some("Moonbeam"), true),
            (false, serde_json::json!([20]), None, false),
            (false, serde_json::json!([]), Some("Moonbeam"), false),
            (true, serde_json::json!([9]), None, false),
            (true, serde_json::json!([31]), None, false),
        ] {
            let mut owed: serde_json::Value = serde_json::from_slice(&external).unwrap();
            let row = &mut owed["state"]["participants"][0];
            row["concentration"] = concentration.into();
            row["conc_saves"] = saves.clone();
            row["conc_spell"] = spell.into();
            let read = serde_json::from_value::<Participant>(row.clone());
            assert_eq!(read.is_ok(), opens, "{concentration} {saves}");
            if let Ok(read) = read {
                // The row writes its three fields back in their place, as they were read.
                let fields = format!(
                    r#""concentration":true,"conc_saves":{saves},{}"successes":"#,
                    spell.map_or(String::new(), |spell| format!(r#""conc_spell":"{spell}","#))
                );
                let text = serde_json::to_string(&read).unwrap();
                assert!(text.contains(&fields), "{text}");
            }
            fs::write(&path, serde_json::to_vec(&owed).unwrap()).unwrap();
            let read = Run::open(&path, campaign).map(|_| ());
            if opens {
                assert_eq!(read, Ok(()), "{saves}");
            } else {
                let error = read.unwrap_err();
                assert!(
                    error.starts_with(&format!("{file}: Invalid saved run: "))
                        && error.contains("concentration"),
                    "{error}"
                );
            }
        }
    }
    /// Every way a step enters the stack keeps the limit.
    #[test]
    fn the_undo_stack_keeps_its_limit_for_a_sync_choice_and_a_rest() {
        let mut run = started();
        while run.step_count() < UNDO_LIMIT {
            run.play(Command::Next);
        }
        let second = run.steps[1].id;
        // The DM takes the sheet's value in the sync panel: a step that the panel makes.
        let before = run.state().clone();
        run.fixture_row(0).set_hp(Some(1));
        run.reconcile_sync_history(&before, &[], &[0]);
        assert_eq!(run.step_count(), UNDO_LIMIT);
        assert_eq!(run.steps[0].id, second, "the oldest step went");
        assert!(run.undo_label().starts_with("Undo: D&D Beyond HP for "));
        run.undo();
        assert_eq!(run.row(0).hp(), before.participants[0].hp());

        // A Setup with a full stack, resumed after a long rest: the rest's step is one more.
        let mut setup = self::run();
        for step in 0..UNDO_LIMIT {
            setup.play(Command::Initiative(step % 3, Some(step as i64)));
        }
        assert_eq!(setup.step_count(), UNDO_LIMIT);
        let newest = setup.undo_label();
        setup.rest_saved_setup(1);
        assert_eq!(setup.step_count(), UNDO_LIMIT);
        assert_eq!(
            setup.undo_label(),
            newest,
            "the rest's fill is no Undo step"
        );
    }
    fn saved_fight(dir: &Path) -> (Run, PathBuf, Uuid) {
        let mut run = started();
        run.play(Command::Damage(0, 5));
        let campaign = stored(&mut run, dir);
        let path = run.path().unwrap().to_path_buf();
        (run, path, campaign)
    }
    fn footer_words(run: &Run) -> String {
        let frame = crate::design::outcome::PaneFrame::new();
        run.run_messages(&frame, false)
            .into_plain()
            .iter()
            .map(|line| line.words.clone())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn a_failed_restore_names_both_files_until_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, path, _) = saved_fight(dir.path());
        run.fail_next_restore();
        run.play(Command::Damage(0, 1));
        run.save().unwrap_err();
        let footer = footer_words(&run);
        assert!(
            footer.contains(path.file_name().unwrap().to_str().unwrap()),
            "{footer}"
        );
        assert_eq!(footer.matches("displaced.json").count(), 1, "{footer}");
        run.press_message(view::RunPress::Replace);
        assert!(saved_on_disk(&run));
        assert!(run.save_problem().is_none());
    }

    #[test]
    fn the_tile_undo_and_save_share_the_file_error() {
        use splat_campaign::file_batch::fail_read;
        let dir = tempfile::tempdir().unwrap();
        let (mut run, path, _) = saved_fight(dir.path());
        run.play(Command::Damage(0, 1));
        fail_read(Some(&path));
        let save = run.save().unwrap_err();
        run.undo();
        let tile = run.join_from_plan(guard_group("Reserve", 1));
        fail_read(None);
        let Err(JoinRefused::Typed(tile)) = tile else {
            panic!("the file cannot be checked")
        };
        let undo = run.undo_refused().unwrap();
        assert!(
            save.contains(path.file_name().unwrap().to_str().unwrap())
                && run.save_problem().as_deref() == Some(&save)
                && [undo, &tile]
                    .iter()
                    .all(|answer| answer.words().as_str().ends_with(&save)),
            "one file diagnosis: {save}, {undo:?}, {tile:?}"
        );
        run.autosave();
        assert!(saved_on_disk(&run));
    }

    fn saved_on_disk(run: &Run) -> bool {
        !run.needs_save()
            && !run.strip().not_saved
            && run.is_held_in(&fs::read(run.path().unwrap()).unwrap())
    }

    /// A run opens from its file with no Undo steps: they end when it closes.
    #[test]
    fn a_reopened_run_starts_its_undo_again() {
        let dir = tempfile::tempdir().unwrap();
        let (run, path, campaign) = saved_fight(dir.path());
        let before = fs::read(&path).unwrap();
        let mut old = Run::open(&path, campaign).unwrap();
        assert_eq!(old.row(0).hp(), run.row(0).hp());
        assert_eq!(old.state().log, run.state().log, "no line is added");
        assert!(old.steps.is_empty());
        assert_eq!(old.empty_undo_reason(), UNDO_NOT_KEPT);
        assert!(!old.needs_save());
        old.autosave();
        assert_eq!(fs::read(&path).unwrap(), before, "opening changes nothing");
        // Its first step is kept from then on, and its Undo gives back the file as it was
        // (#1089); Redo gives back the step's save.
        old.play(Command::Damage(1, 2));
        old.save().unwrap();
        let stepped = fs::read(&path).unwrap();
        old.undo();
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "the whole file from before the step"
        );
        old.redo();
        assert_eq!(fs::read(&path).unwrap(), stepped);
        // A file cut short does not open, and stays as it is.
        let whole = fs::read(&path).unwrap();
        assert!(Run::open(&path, campaign).is_ok());
        let cut = &whole[..whole.len() - 10];
        fs::write(&path, cut).unwrap();
        assert!(Run::open(&path, campaign).is_err());
        assert_eq!(fs::read(&path).unwrap(), cut);
        // A row may not leave its definition out.
        let mut saved: serde_json::Value = serde_json::from_slice(&whole).unwrap();
        let row = saved["state"]["participants"][0].as_object_mut().unwrap();
        assert!(row.remove("definition").is_some());
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        assert!(Run::open(&path, campaign).is_err());
        assert!(fight_summary(&path, campaign).is_err());
    }
    #[test]
    fn a_run_with_a_schema_one_copy_does_not_open_and_is_kept() {
        fn downgrade(value: &mut serde_json::Value) {
            if value
                .get("fields")
                .is_some_and(|f| f.get("splat_schema").is_some())
            {
                value["fields"]["splat_schema"] = 1.into();
                value["body"] = "## Actions\nSpear attack.\n".into();
            } else {
                match value {
                    serde_json::Value::Object(map) => map.values_mut().for_each(downgrade),
                    serde_json::Value::Array(values) => values.iter_mut().for_each(downgrade),
                    _ => {}
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started();
        run.play(Command::Damage(0, 5));
        run.play(Command::Next);
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = run.storage.as_ref().unwrap().path.to_path_buf();
        assert!(Run::open(&path, campaign).is_ok());
        let mut copy: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        downgrade(&mut copy);
        let before = serde_json::to_string_pretty(&copy).unwrap();
        fs::write(&path, &before).unwrap();
        assert!(
            Run::open(&path, campaign)
                .err()
                .unwrap()
                .contains("Unsupported content schema; expected 2")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    /// Change the saved file behind the run's back, as a vault sync tool would.
    fn run_with_changed_file() -> (tempfile::TempDir, Run, PathBuf, Vec<u8>, Uuid) {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = run.path().unwrap().to_path_buf();
        let mut other = Run::open(&path, campaign).unwrap();
        other.play(Command::Next);
        other.save().unwrap();
        let external = fs::read(&path).unwrap();
        run.play(Command::Damage(0, 5));
        assert!(run.save().is_err());
        (dir, run, path, external, campaign)
    }
    /// Redo is one state machine with Undo (`Run::travelled`): it puts back the step Undo took
    /// last, with the exact state and dice, on disk first; steps come back in order; a roll or
    /// a new step since the Undo ends it; a file that changed on disk refuses it.
    #[test]
    fn redo_puts_back_the_undone_step_on_disk_first() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = run.path().unwrap().to_path_buf();
        let state = |run: &Run| serde_json::to_value(run.state()).unwrap();
        let on_disk = |path: &Path| state(&Run::open(path, campaign).unwrap());
        // #1138: the concentration saves a row owes are saved with the run, oldest first.
        run.play(Command::Concentration(1, true));
        run.play(Command::Damage(1, 40));
        run.play(Command::Damage(1, 4));
        run.save().unwrap();
        let reopened = Run::open(&path, campaign).unwrap();
        assert_eq!(reopened.row(1).conc_saves(), [20, 10]);
        assert_eq!(
            reopened.conc_save_dc(1),
            Some(20),
            "a reopened fight keeps its saves"
        );
        // A step that rolls: its dice are part of what Redo puts back.
        run.play(Command::Condition(0, "Fire Breath recharge 5-6".into()));
        run.play(Command::Recharge(0, 1));
        run.fixture_state().random = Random::controlled([5, 1]);
        run.play(Command::Recharge(0, 1));
        let rolled = state(&run);
        let label = run.undo_label();
        assert_eq!(run.redo_label(), None, "nothing undone yet");
        run.undo();
        assert_eq!(run.row(0).conditions[1], "Fire Breath spent");
        let name = label.trim_start_matches("Undo: ");
        assert_eq!(run.redo_label(), Some(format!("Redo: {name}")));
        run.redo();
        assert_eq!(state(&run), rolled, "the exact state, dice too");
        assert_eq!(on_disk(&path), rolled, "the file holds it");
        assert_eq!(run.undo_label(), label);
        assert_eq!(run.redo_label(), None);
        // Two steps come back in order.
        run.play(Command::Damage(1, 3));
        let both = state(&run);
        run.undo();
        run.undo();
        assert_eq!(run.redo_label(), Some(format!("Redo: {name}")));
        run.redo();
        assert_eq!(
            run.redo_label()
                .as_deref()
                .map(|l| l.starts_with("Redo: 3 damage")),
            Some(true)
        );
        run.redo();
        assert_eq!(state(&run), both);
        // A roll since the Undo ends Redo: putting back the older state would drop its line.
        run.undo();
        run.roll_dice("1d1+3").unwrap();
        assert_eq!(run.redo_label(), None, "a roll ends Redo");
        let kept = state(&run);
        run.redo();
        assert_eq!(state(&run), kept, "Redo does nothing");
        // A new step ends it.
        run.undo();
        run.play(Command::Damage(1, 1));
        assert!(
            matches!(run.redo(), Redo::None),
            "a new step drops what Redo held"
        );
        // A file that changed on disk refuses it, and nothing changes.
        run.undo();
        let mut other = Run::open(&path, campaign).unwrap();
        other.play(Command::Next);
        other.save().unwrap();
        let external = fs::read(&path).unwrap();
        let kept = state(&run);
        run.error = Some("Keep this notice".into());
        run.redo();
        assert_eq!(
            run.error.as_deref(),
            Some("Keep this notice"),
            "a refused move has no page effects"
        );
        assert_eq!(state(&run), kept);
        assert_eq!(fs::read(&path).unwrap(), external);
        assert_eq!(
            run.undo_refused()
                .map(|refusal| refusal.words().as_str().to_owned()),
            Some(
                "Nothing was redone for 1 damage to Guard 2. The run file changed on disk. \
                 Choose how to keep this run first."
                    .to_owned()
            )
        );

        // #1089: Undo and Redo put back the file's own bytes, words that Splat did not write
        // too: a field Splat does not read, another field order, no spaces, and an escape that
        // a sync tool wrote.
        let dir = tempfile::tempdir().unwrap();
        let encounter = Uuid::new_v4();
        let mut fight = super::tests::run();
        fight.source = encounter;
        begin(&mut fight);
        fight
            .configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = fight.path().unwrap().to_path_buf();
        let splat_wrote = fs::read(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&splat_wrote).unwrap();
        value["state"]["synced_by"] = "a sync tool".into();
        let name = format!("\"{}\"", fight.name);
        let first = fight.name.chars().next().unwrap();
        let escaped = format!("\"\\u{:04x}{}\"", first as u32, &fight.name[1..]);
        let foreign = serde_json::to_string(&value)
            .unwrap()
            .replacen(&name, &escaped, 1)
            .into_bytes();
        assert!(String::from_utf8_lossy(&foreign).contains(&escaped));
        assert!(
            !splat_wrote.starts_with(&foreign[..20]),
            "another field order"
        );
        fs::write(&path, &foreign).unwrap();
        let mut fight = Run::open(&path, campaign).unwrap();
        assert!(!fight.needs_save(), "the run reads as its file");
        // A: a step, saved.
        fight.play(Command::Damage(0, 2));
        fight.save().unwrap();
        let after_a = fs::read(&path).unwrap();
        fight.undo();
        assert_eq!(
            fs::read(&path).unwrap(),
            foreign,
            "Undo puts back the bytes from before the step"
        );
        assert!(!fight.needs_save(), "the file holds the run");
        fight.redo();
        assert_eq!(
            fs::read(&path).unwrap(),
            after_a,
            "Redo puts back the bytes the step wrote"
        );
        fight.undo();
        assert_eq!(fs::read(&path).unwrap(), foreign, "and Undo again");
        fight.redo();
        // A concentration step (`Command::Concentrate`): Undo puts back the bytes from before
        // it, and Redo the bytes it wrote.
        let before_cast = fs::read(&path).unwrap();
        fight.concentrate_on(0, "Moonbeam");
        fight.save().unwrap();
        let cast = fs::read(&path).unwrap();
        assert_ne!(cast, before_cast, "the step is saved");
        fight.undo();
        assert_eq!(fs::read(&path).unwrap(), before_cast, "Undo of Concentrate");
        fight.redo();
        assert_eq!(fs::read(&path).unwrap(), cast, "Redo of Concentrate");
        fight.undo();
        // B: an unrelated change with no step of its own, saved. Undo of A keeps it: the bytes
        // from before A do not hold it, so the run as it stands is written.
        assert!(fight.follow_prep(encounter, "The bridge is out."));
        fight.save().unwrap();
        fight.undo();
        assert_ne!(fs::read(&path).unwrap(), foreign);
        let reopened = Run::open(&path, campaign).unwrap();
        assert!(
            reopened.setup_details.contains("The bridge is out."),
            "B stays"
        );
        assert_eq!(state(&reopened), state(&fight), "A went");
    }
    /// A planned group's Undo puts back the file's own bytes from before the add, and only
    /// then the roster; a file that changed since refuses it and changes nothing; a later
    /// write of the run's file by Splat itself (Save as a new run, a revised Prep) ends the
    /// join, and its Undo then writes nothing.
    #[test]
    fn a_planned_groups_undo_puts_back_the_file_first() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = run();
        let encounter = Uuid::new_v4();
        run.source = encounter;
        begin(&mut run);
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        // Bytes that Splat would not write itself: the Undo must give back these, not a
        // new save of the same run.
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let compact = serde_json::to_vec(&value).unwrap();
        fs::write(&path, &compact).unwrap();
        run.save_step(SaveMove::Read(compact.clone()));
        let roster = run.participant_count();
        let ticket = |run: &Run| run.newest_step_result().unwrap().ticket_for_caller_test();

        // A sync changes the clean run file, then the tile adds a group: the add is written
        // first, so the changed file refuses it, with its reason, and neither the roster, the
        // Undo steps, the file nor the tile's result shows the group.
        let synced = b"{\"changed\": \"by a sync tool before the add\"}".to_vec();
        fs::write(&path, &synced).unwrap();
        let steps = run.step_count();
        assert_eq!(
            match run.join_from_plan(guard_group("Reserve", 2)).unwrap_err() {
                JoinRefused::Typed(refusal) => refusal.words().as_str().to_owned(),
                JoinRefused::Words(words) => panic!("the write refuses, typed: {words}"),
            },
            format!(
                "The group Reserve was not added to {}. The run file changed on disk. Choose how \
                 to keep this run first.",
                run.name
            )
        );
        assert_eq!(
            (run.participant_count(), run.step_count()),
            (roster, steps),
            "the refused add left the roster and the Undo steps"
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            synced,
            "the file keeps the sync's bytes"
        );
        assert!(run.plan_join_result().is_none(), "no result says Added");
        // The sync's change goes back: the file holds the run's own bytes again.
        fs::write(&path, &compact).unwrap();

        run.join_from_plan(guard_group("Reserve", 2)).unwrap();
        assert!(
            !run.strip().not_saved,
            "the written retry ends the conflict"
        );
        assert_eq!(
            Run::open(&path, campaign)
                .unwrap()
                .state()
                .participants
                .len(),
            roster + 2,
            "the plan writes the group before returning"
        );
        run.save().unwrap();
        assert_eq!(run.participant_count(), roster + 2);
        let joined = ticket(&run);
        run.undo_plan_join(ticket(&run)).unwrap();
        assert!(run.redo_step().is_none(), "a tile arrival leaves no Redo");
        assert_eq!(fs::read(&path).unwrap(), compact);
        assert_eq!(run.participant_count(), roster);
        assert!(
            run.step_results().get_by(&joined).is_none(),
            "the ticket ended"
        );
        assert!(run.plan_join_result().is_none());
        assert!(!run.needs_save());

        run.join_from_plan(guard_group("Reserve", 2)).unwrap();
        run.save().unwrap();
        let added = fs::read(&path).unwrap();
        let outside = b"{\"changed\": \"by a sync tool\"}".to_vec();
        fs::write(&path, &outside).unwrap();
        let held = ticket(&run);
        assert_eq!(
            run.undo_plan_join(held).unwrap_err().words().as_str(),
            "Nothing was undone for add Reserve. The run file changed on disk. Choose how to \
             keep this run first."
        );
        assert_eq!(fs::read(&path).unwrap(), outside);
        assert_eq!(run.participant_count(), roster + 2);
        assert!(run.plan_join_result().is_some());

        // A refused copy cannot consume the ticket or rebuild the exact Undo bytes.
        let original = run.id;
        run.fixture_writes()
            .push_back(Some(splat_campaign::file_batch::Written::Refused(
                splat_campaign::file_batch::Refusal::Exists,
            )));
        let refused = run.save_as_new_run().is_err()
            && run.id == original
            && run.path() == Some(path.as_path())
            && run.plan_join_result().is_some()
            && run.has_disk_conflict()
            && run.undo_refused().is_some();
        fs::write(&path, added).unwrap();
        run.undo_plan_join(ticket(&run)).unwrap();
        let exact = fs::read(&path).unwrap() == compact;
        assert!(
            refused && exact,
            "refused copy keeps the ticket and exact Undo: {refused}, {exact}"
        );

        // Restore the conflict for the copy choice.
        run.join_from_plan(guard_group("Reserve", 2)).unwrap();
        fs::write(&path, &outside).unwrap();
        let _ = run.undo_plan_join(ticket(&run));

        // (a) The DM keeps both files: Save as a new run writes this run to a new file. The
        // join ends, and its Undo puts nothing into the new file.
        let copy = run.save_as_new_run();
        assert!(
            copy.is_ok()
                && saved_on_disk(&run)
                && run.id != original
                && Run::open(run.path().unwrap(), campaign).unwrap().id == run.id
                && run.plan_join_result().is_none()
                && run.copy_failure.is_none(),
            "written copy owns its file: {copy:?}"
        );
        let new_path = run.path().unwrap().to_path_buf();
        assert_ne!(new_path, path);
        let new_file = fs::read(&new_path).unwrap();
        assert!(
            run.plan_join_result().is_none(),
            "another file ends the join"
        );
        let in_fight = run.participant_count();
        run.undo_plan_join(ticket(&run)).unwrap();
        assert_eq!(fs::read(&new_path).unwrap(), new_file, "the new file stays");
        assert_eq!(fs::read(&path).unwrap(), outside, "and the changed one");
        assert_eq!(run.participant_count(), in_fight);

        // The first write saves a pending change. Only the group's write is refused.
        run.play(Command::Next);
        run.fixture_writes().extend([
            None,
            Some(splat_campaign::file_batch::Written::Refused(
                splat_campaign::file_batch::Refusal::Changed,
            )),
        ]);
        let add = run.join_from_plan(guard_group("Reserve", 1));
        let words = footer_words(&run);
        let refused = add.is_err()
            && run.has_disk_conflict()
            && run.plan_join_result().is_none()
            && run.participant_count() == in_fight
            && words.contains("changed on disk");
        let before_add = fs::read(&new_path).unwrap();
        let joined = run.join_from_plan(guard_group("Reserve", 1)).is_ok()
            && saved_on_disk(&run)
            && run.plan_join_result().is_some();
        run.undo_plan_join(ticket(&run)).unwrap();
        let restored = fs::read(&new_path).unwrap() == before_add;
        assert_eq!(
            [refused, joined, restored],
            [true; 3],
            "refused add, written retry and exact Undo: {words}"
        );

        // (b) A revised Prep of this run's encounter is saved after the add: the join ends,
        // and its Undo does not put back the old Prep.
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        assert!(run.plan_join_result().is_some());
        let joined = ticket(&run);
        assert!(run.follow_prep(encounter, "The ford is high tonight."));
        run.autosave();
        let revised = fs::read(&new_path).unwrap();
        assert!(String::from_utf8_lossy(&revised).contains("The ford is high tonight."));
        assert!(
            run.plan_join_result().is_none(),
            "a later save ends the join"
        );
        let in_fight = run.participant_count();
        run.undo_plan_join(joined).unwrap();
        assert_eq!(
            fs::read(&new_path).unwrap(),
            revised,
            "the revised Prep stays"
        );
        assert_eq!(run.participant_count(), in_fight);
        assert!(!run.needs_save());

        // (c) A change with no step of its own, not saved yet: Undo takes the group out and
        // that change stays. The file's bytes from before the add do not hold the change: the
        // change marks them `Rebuilt`, and the Undo writes the run as Splat serializes it
        // (#1089). A field that Splat does not write, which a sync tool put in the state,
        // goes with them, as with any save of a change.
        let mut value: serde_json::Value = serde_json::from_slice(&revised).unwrap();
        value["state"]["synced_by"] = "a sync tool".into();
        let synced = serde_json::to_vec_pretty(&value).unwrap();
        fs::write(&new_path, &synced).unwrap();
        run.save_step(SaveMove::Read(synced));
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        let joined = ticket(&run);
        assert!(run.follow_prep(encounter, "The ford is low now."));
        run.undo_plan_join(joined).unwrap();
        assert_eq!(run.participant_count(), in_fight, "the group went");
        let undone = fs::read(&new_path).unwrap();
        assert_ne!(undone, revised, "not the file from before the Prep change");
        assert!(
            !String::from_utf8_lossy(&undone).contains("synced_by"),
            "the field Splat does not write goes: the bytes from before the add were rebuilt"
        );
        assert!(String::from_utf8_lossy(&undone).contains("The ford is low now."));
        assert_eq!(
            Run::open(&new_path, campaign)
                .unwrap()
                .state()
                .participants
                .len(),
            in_fight,
            "the file holds the run without the group"
        );
        assert!(!run.needs_save(), "the file holds the run");

        // (d) A later step and a save end the add's ticket, not what the step is: the Undo of
        // the add leaves nothing to redo, not even the step undone before it.
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        run.play(Command::Damage(0, 1));
        run.save().unwrap();
        assert!(run.plan_join_result().is_none(), "the save ends the ticket");
        run.undo();
        assert!(run.redo_label().is_some());
        run.undo();
        assert_eq!(
            run.redo_label(),
            None,
            "the Undo of a planned group's add gives no Redo"
        );
    }
    #[test]
    fn a_changed_file_stops_saving_and_autosave_does_not_retry() {
        let (_dir, mut run, path, external, _) = run_with_changed_file();
        assert!(run.has_disk_conflict());
        // #1020: Undo checks the file before the roster. It refuses, says why in the run's
        // footer, and changes nothing: the step, the roster and the outside bytes stay.
        let state = serde_json::to_value(run.state()).unwrap();
        let steps = run.step_count();
        run.undo();
        assert_eq!(
            serde_json::to_value(run.state()).unwrap(),
            state,
            "the roster is as it was"
        );
        assert_eq!(run.step_count(), steps, "the step stays");
        assert_eq!(
            fs::read(&path).unwrap(),
            external,
            "the file keeps its bytes"
        );
        assert_eq!(
            run.undo_refused()
                .map(|refusal| refusal.words())
                .unwrap()
                .as_str(),
            format!(
                "Nothing was undone for 5 damage to {}. The run file changed on disk. Choose \
                 how to keep this run first.",
                run.row(0).name
            )
        );
        // Dismissing the Undo answer leaves the two choices for the unsaved fight.
        use view::RunPress;
        let frame = crate::design::outcome::PaneFrame::new();
        let choices = |run: &Run| {
            let lines = run.run_messages(&frame, false).into_plain();
            let line = lines
                .iter()
                .find(|line| line.words.contains("The run file changed on disk."))
                .unwrap();
            assert_eq!(line.press_choice(0).unwrap().id, RunPress::SaveAsNew);
            let replace = line.choices.len() - 1;
            assert_eq!(line.press_choice(replace).unwrap().id, RunPress::Replace);
            (replace == 2).then(|| line.press_choice(1).unwrap())
        };
        let dismiss = choices(&run).unwrap();
        assert_eq!(dismiss.id, RunPress::DismissRefusal);
        run.run_press(Some(dismiss), &mut None);
        assert!(run.undo_refused().is_none());
        assert!(choices(&run).is_none() && run.needs_save());
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert_eq!(fs::read(&path).unwrap(), external);
        assert!(run.needs_save());
        assert!(run.strip().not_saved);

        let original = run.storage.as_ref().unwrap().baseline().unwrap();
        fs::write(&path, &**original).unwrap();
        run.save().unwrap();
        let written = fs::read(&path).unwrap();
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert_ne!(
            fs::read(&path).unwrap(),
            written,
            "a written retry resumes autosave"
        );
    }
    #[test]
    fn keeping_this_run_replaces_the_changed_file_and_saving_works_again() {
        let (_dir, mut run, path, _, campaign) = run_with_changed_file();
        let hp = run.row(0).hp();
        run.keep_this_run().unwrap();
        assert!(!run.needs_save());
        assert!(!run.strip().not_saved);
        let replaced = Run::open(&path, campaign).unwrap();
        assert_eq!(replaced.row(0).hp(), hp);
        // A later change saves by itself, as it did before the conflict.
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert!(!run.needs_save());
        assert_eq!(
            Run::open(&path, campaign).unwrap().state().participants[0].hp(),
            hp.map(|hp| hp - 1)
        );
    }
    #[test]
    fn saving_as_a_new_run_keeps_both_files() {
        let (dir, mut run, path, external, campaign) = run_with_changed_file();
        let hp = run.row(0).hp();
        let before = run.timeline_fact();
        let mut story = crate::timeline::Book::default();
        story.record_change(None, &before, None, None);
        // Review of PR 338 (P2): the newest step's result stays with the run through Save as
        // a new run (its file gets a new id; the results keep their scope).
        let shown = |run: &Run| {
            run.newest_step_result()
                .map(|shown| shown.order_for_caller_test())
        };
        let result = shown(&run);
        assert!(result.is_some(), "iter-28-R-P2: a result before");
        run.save_as_new_run().unwrap();
        assert_eq!(shown(&run), result, "iter-28-R-P2: the same result after");
        // A later step's Undo still works, and gives back that result.
        run.play(Command::Damage(1, 1));
        assert_ne!(shown(&run), result);
        run.undo();
        assert_eq!(
            shown(&run),
            result,
            "iter-28-R-P2: Undo of a later step gives it back"
        );
        story.record_change(Some(&before), &run.timeline_fact(), None, None);
        assert!(matches!(story.events(), [event] if event.run == Some(run.id)));
        assert!(!run.has_disk_conflict());
        assert_eq!(fs::read(&path).unwrap(), external);
        let new_path = run.path().unwrap().to_path_buf();
        assert_ne!(new_path, path);
        assert_eq!(new_path.parent(), Some(dir.path()));
        let copy = Run::open(&new_path, campaign).unwrap();
        assert_eq!(copy.row(0).hp(), hp);
        let other = Run::open(&path, campaign).unwrap();
        assert_ne!(copy.id, other.id);
        assert_eq!(copy.name, "Ambush");
        assert!(copy.live_info().unwrap().label.starts_with("Copy 1 · "));
    }
    #[test]
    fn recovery_copies_resume_the_last_closed_run_and_preserve_external_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started_run_in(dir.path(), campaign);
        let original_id = run.id;
        let original = run.path().unwrap().to_path_buf();
        let bytes = fs::read(&original).unwrap();
        fs::write(&original, [bytes.as_slice(), b"\n"].concat()).unwrap();
        run.play(Command::Damage(0, 1));
        assert!(run.save().is_err());
        run.save_as_new_run().unwrap();
        assert!(run.close_run());
        let latest = run.id;
        let copies = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(copies[0].id, Some(latest));
        assert_eq!(copies[0].encounter, "Ambush");
        assert!(copies[0].label.starts_with("Copy 1 · Round "));
        assert!(copies[0].label.contains(" · Last: "));
        let old = copies
            .iter()
            .find(|copy| copy.id == Some(original_id))
            .unwrap();
        assert!(old.label.starts_with("Changed on disk · "));
        assert_eq!(
            fs::read(&original).unwrap(),
            [bytes.as_slice(), b"\n"].concat()
        );
        // FM8 (review of PR 326), Q-o (round 30 G181): a run opened and not closed (B) does not
        // take first place in the list on disk from A, which was closed last. The heading says
        // the order of the rows as the page arranges them (`Arranged::in_progress_order`); no
        // row's label carries an order word.
        {
            let _opened = Run::open(&original, campaign).unwrap();
            let rows = Run::list(dir.path(), campaign).unwrap().runs;
            assert_eq!(rows[0].id, Some(latest), "iter-28-R-FM8: A first");
            assert!(
                rows.iter()
                    .all(|row| !row.label.to_lowercase().contains("closed")),
                "Q-o: no row carries an order word: {:?}",
                rows.iter().map(|row| &row.label).collect::<Vec<_>>()
            );
        }
        let mut old = Run::open(&original, campaign).unwrap();
        assert!(old.close_run());
        assert_eq!(
            Run::list(dir.path(), campaign).unwrap().runs[0].id,
            Some(original_id)
        );
    }

    #[test]
    fn shared_run_state_words_never_show_round_zero() {
        for (round, paused, ended, expected) in [
            (0, false, false, "Setup"),
            (0, true, false, "Setup · Paused"),
            (2, false, false, "Round 2"),
            (2, true, false, "Round 2 · Paused"),
            (2, false, true, "Ended · Round 2"),
        ] {
            assert_eq!(state_words(round, paused, ended), expected);
        }
    }

    #[test]
    fn close_is_refused_in_every_phase_while_sync_has_not_finished() {
        for phase in [
            Phase::Setup,
            Phase::Running,
            Phase::Ended {
                outcome: "Won".into(),
            },
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut run = started();
            run.fixture_state().phase = phase.clone();
            run.configure_storage(Uuid::new_v4(), dir.path(), Initiative::default())
                .unwrap();
            run.syncs.insert(
                0,
                crate::combat_sync::CombatSync::simulated_conflict(1, 10, 1),
            );
            assert_eq!(run.close_block(), Some(CLOSE_BLOCKED), "{phase:?}");
            assert!(!run.close_run(), "{phase:?}");
            assert_eq!(run.error.as_deref(), Some(CLOSE_BLOCKED), "{phase:?}");
            linked(&mut run, 0, "11");
            let mut sync =
                crate::combat_sync::CombatSync::simulated_state(SyncState::Matching, 11, 10, 1);
            sync.open_rest(true);
            sync.take_rest().unwrap();
            run.syncs.insert(0, sync);
            run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
            assert!(
                run.pending_sync(),
                "the reply still belongs to this {phase:?} run"
            );
            assert_eq!(run.close_block(), Some(CLOSE_BLOCKED), "{phase:?}");
            run.toggle_party_sync();
            let review = run.stopping().expect("review the action before stopping");
            assert!(review.queued[0].contains("long rest"));
            run.answer_stop(true);
            assert!(!run.pending_sync());
            if run.ended() {
                let mut sync =
                    crate::combat_sync::CombatSync::simulated_state(SyncState::Matching, 11, 10, 1);
                sync.open_rest(true);
                sync.take_rest().unwrap();
                run.syncs.insert(0, sync);
                run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
                run.syncs.get_mut(&0).unwrap().simulate_lost_action();
                run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
                assert!(
                    run.syncs().get(&0).is_some_and(|s| s.failed_action()),
                    "the ended fight keeps the failed rest"
                );
                assert_eq!(run.close_block(), None);
                run.syncs.get_mut(&0).unwrap().end_action_notice();
                run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
                assert!(!run.syncs().contains_key(&0), "the notice was dismissed");
            }
            run.error = None;
            assert!(run.close_run(), "{phase:?}");
        }
    }
    pub(super) fn linked(run: &mut Run, index: usize, character: &str) {
        let mut definition = (*run.row(index).definition).clone();
        definition.fields.insert(
            "splat_external".into(),
            serde_yaml_ng::from_str(&format!(
                "{{provider: dndbeyond, campaign_id: '1', character_id: '{character}'}}"
            ))
            .unwrap(),
        );
        run.fixture_row(index).definition = std::sync::Arc::new(definition);
    }
    #[test]
    fn sync_party_starts_only_those_that_are_off_and_keeps_a_conflict() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "22");
        run.syncs.insert(
            0,
            crate::combat_sync::CombatSync::simulated_conflict(11, 10, 1),
        );
        assert!(matches!(
            run.party_sync_plan(),
            PartySync::Start(ref start) if start == &vec![1]
        ));
        run.toggle_party_sync();
        assert!(run.syncs()[&1].enabled);
        assert_eq!(
            run.syncs()[&0].state(),
            crate::combat_sync::SyncState::Conflict,
            "the running sync keeps its conflict"
        );
    }
    #[test]
    fn a_run_that_keeps_the_party_synced_starts_by_itself_and_respects_a_stop() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "22");
        let (campaign, _) = remote_identity(run.row(0)).unwrap();
        let ctx = StateContext::new();
        run.keep_party_synced();

        run.tick_sync(&ctx, None, Some(&campaign));
        assert!(run.syncs().is_empty(), "no connection, so nothing to start");
        run.tick_sync(&ctx, Some(&test_login(1)), Some("another campaign"));
        assert!(run.syncs().is_empty(), "only this campaign's players");

        let mut login = test_login(1);
        run.tick_sync(&ctx, Some(&login), Some(&campaign));
        assert_eq!(run.syncs()[&0].state(), SyncState::FirstRead);
        assert_eq!(run.syncs()[&1].state(), SyncState::FirstRead);
        assert!(!run.syncs().contains_key(&2), "a creature has no sheet");

        login.renew(crate::auth::Credentials::for_test(
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        ));
        run.tick_sync(&ctx, Some(&login), Some(&campaign));
        assert!(
            run.syncs()[&0].enabled && run.syncs()[&1].enabled,
            "renewal keeps the linked players in sync"
        );
        drop(login);

        // A lost connection comes back. Both linked sheets start with a fresh read.
        run.tick_sync(&ctx, None, Some(&campaign));
        assert!(run.syncs()[&0].session_lost() && run.syncs()[&1].session_lost());
        run.tick_sync(&ctx, Some(&test_login(2)), Some(&campaign));
        assert!(run.syncs()[&0].enabled && !run.syncs()[&0].session_lost());
        assert!(run.syncs()[&1].enabled && !run.syncs()[&1].session_lost());

        // A stop while disconnected still applies after reconnecting.
        run.tick_sync(&ctx, None, Some(&campaign));
        run.toggle_party_sync();
        assert!(!run.keeps_party_synced());
        run.tick_sync(&ctx, Some(&test_login(3)), Some(&campaign));
        assert!(!run.syncs()[&0].enabled && !run.syncs()[&1].enabled);
        run.toggle_party_sync();
        assert!(run.syncs()[&0].enabled && run.syncs()[&1].enabled);

        // A failed read for one player must not turn a group restart into
        // a restart for the other player only.
        run.syncs.get_mut(&0).unwrap().error = Some("Could not read the sheet.".into());
        run.toggle_party_sync();
        assert!(!run.syncs()[&0].enabled && !run.syncs()[&1].enabled);
        run.toggle_party_sync();
        assert_eq!(run.syncs()[&0].state(), SyncState::FirstRead);
        assert_eq!(run.syncs()[&1].state(), SyncState::FirstRead);

        // Damage can precede even the first read. The run already owns it.
        let player = &mut run.fixture_state().participants[0];
        player.started = SheetShadow::of(player);
        let name = player.shown_name();
        run.play(Command::Damage(0, 2));
        run.toggle_party_sync();
        assert_eq!(run.stopping().unwrap().changes, [name]);
        run.answer_stop(false);
        assert!(run.keeps_party_synced());
    }
    fn test_login(epoch: u64) -> crate::auth::Login {
        let hour = std::time::Duration::from_secs(3600);
        crate::auth::Login::new(epoch, crate::auth::Credentials::for_test(hour, hour))
    }
    #[test]
    fn a_finished_run_keeps_its_results_and_undoing_the_end_syncs_again() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let (remote, _) = remote_identity(run.row(0)).unwrap();
        run.keep_party_synced();
        let ctx = StateContext::new();
        run.tick_sync(&ctx, Some(&test_login(1)), Some(&remote));
        assert!(run.syncs()[&0].enabled);

        run.play(Command::End("Won".into()));
        run.tick_sync(&ctx, Some(&test_login(1)), Some(&remote));
        assert!(run.syncs().is_empty(), "no read can change the result");

        run.undo();
        assert_eq!(
            run.page.panel,
            Panel::Reference,
            "undo an ending returns to Reference"
        );
        assert!(
            !run.ended(),
            "an ending made in this opening goes at once, as on main"
        );
        run.tick_sync(&ctx, Some(&test_login(1)), Some(&remote));
        assert!(run.syncs()[&0].enabled);

        // Continue fight is the same for sync as Undo of the ending.
        run.play(Command::End("Won".into()));
        run.tick_sync(&ctx, Some(&test_login(1)), Some(&remote));
        assert!(run.syncs().is_empty());
        run.run_command(Command::Continue);
        run.tick_sync(&ctx, Some(&test_login(1)), Some(&remote));
        assert!(run.syncs()[&0].enabled, "sync starts again by itself");
        assert!(
            run.syncs()[&0].conflict_keys().is_empty() && !run.pending_sync(),
            "and sends nothing before its first read"
        );

        // A sheet that changed after the ending. The first read after Continue fight takes
        // its value, and Undo of Continue fight keeps it: the sheet's value is a fact, and
        // not a step.
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        run.keep_party_synced();
        run.play(Command::End("Won".into()));
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        reopened.run_command(Command::Continue);
        first_sync(&mut reopened, max, 9);
        assert_eq!(reopened.row(0).hp(), Some(max - 9));
        assert_eq!(reopened.undo_label(), "Undo: continue fight");
        reopened.undo();
        assert!(reopened.ended());
        assert_eq!(reopened.row(0).hp(), Some(max - 9));

        // The same with the Timeline, the plan row and the next fight's HP.
        the_fight_played_last_goes_on(Walk::Synced);
    }
    #[test]
    fn a_read_only_sheet_leaves_the_runs_value_alone_at_a_first_read() {
        use crate::combat_sync::CombatSync;
        let mut run = started();
        linked(&mut run, 0, "11");
        let (remote, _) = remote_identity(run.row(0)).unwrap();
        let sheet = serde_json::json!({
            "id": 11,
            "inspiration": true,
            "removedHitPoints": 3,
            "temporaryHitPoints": 3,
            "deathSaves": {"successCount": 1, "failCount": 0},
            "conditions": [{"id": 11, "level": null}],
        });
        let mut last = CombatSync::default();
        last.enabled = true;
        last.simulate_sheet(11, 20, &sheet);
        run.fixture_row(0).combat_values = last.values().clone();
        run.fixture_row(0).set_hp(Some(10));
        let mut sync = CombatSync::default();
        sync.enabled = true;
        sync.simulate_sheet(11, 20, &sheet);
        run.syncs.insert(0, sync);

        run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some(&remote));

        assert_eq!(run.syncs()[&0].state(), SyncState::ReadOnly);
        assert_eq!(run.row(0).hp(), Some(10));
        assert!(run.close_block().is_none());
        run.spend_inspiration(0);
        assert!(run.spent_inspiration().contains(&run.row(0).key));
        assert_eq!(
            run.syncs()[&0].values()["inspiration"]["inspiration"],
            true,
            "the run records the spend without queuing a read-only edit"
        );
        assert!(
            !run.pending_sync(),
            "a read-only sheet has no write to finish"
        );
        assert!(run.sync_loss().is_none());
        assert!(run.closes_without_asking());
    }
    #[test]
    fn keeping_the_party_synced_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut first = run();
        first
            .configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        first.keep_party_synced();
        first.save().unwrap();
        let path = first.path().unwrap().to_path_buf();
        assert!(Run::open(&path, campaign).unwrap().keeps_party_synced());
    }
    #[test]
    fn a_session_that_ends_stops_each_sync_says_so_and_keeps_unsent_changes_counted() {
        use crate::combat_sync::CombatSync;
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "12");
        let name = run.row(0).name.clone();
        let (campaign, _) = remote_identity(run.row(0)).unwrap();
        run.syncs.insert(
            0,
            CombatSync::simulated_state(SyncState::Pending, 11, 10, 0),
        );
        assert!(
            run.sync_editor(0).is_some() && run.sync_editor(1).is_none(),
            "only the active sheet has an editor"
        );
        run.stop_simulating_sync();
        assert!(run.close_block().is_some(), "on their way: wait for them");

        run.tick_sync(&StateContext::new(), None, Some(&campaign));

        let sync = &run.syncs()[&0];
        assert!(!sync.enabled);
        // It has a change it could not send, so the row says that, not only that sync stopped.
        assert_eq!(sync.state(), SyncState::NotSent);
        assert_eq!(
            run.sync_word(0),
            Some(SyncState::NotSent),
            "the row says so"
        );
        assert!(run.strip().sync_stopped, "the header and strip say so");
        assert!(run.pending_sync(), "the changes still count");
        assert_eq!(run.stranded_names(), vec![name.clone()]);
        assert_eq!(run.pending_sync_names(), vec![name]);
        assert!(
            run.close_block().is_none(),
            "no session must not trap the run"
        );
        // Sync party starts it again, with the row that was never on.
        assert!(matches!(
            run.party_sync_plan(),
            PartySync::Start(ref start) if start == &vec![0, 1]
        ));
        run.syncs.get_mut(&0).unwrap().start();
        assert!(!run.syncs()[&0].session_lost());
        assert!(!run.strip().sync_stopped);
    }
    /// A linked participant with sync on, showing a sheet with this much damage taken. Its
    /// maximum is the test creature's.
    fn matched_with_sheet(damage: i64) -> (Run, String, i64) {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.row(0).max_hp.unwrap();
        let name = run.row(0).name.clone();
        run.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_sheet(&mut run, max, damage);
        run.notice = None;
        (run, name, max)
    }
    fn connected_tick(run: &mut Run) {
        run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
    }
    fn offline_tick(run: &mut Run) {
        run.tick_sync(&StateContext::new(), None, Some("1"));
    }
    fn read_sheet(run: &mut Run, max: i64, damage: i64) {
        run.syncs
            .get_mut(&0)
            .unwrap()
            .simulate_read(11, max, damage);
        connected_tick(run);
    }
    fn reconnect(run: &mut Run) {
        run.syncs.get_mut(&0).unwrap().start();
        connected_tick(run);
    }
    #[test]
    fn a_change_made_during_a_stop_survives_reconnect_as_a_conflict() {
        let (mut run, name, max) = matched_with_sheet(5);
        assert_eq!(run.row(0).hp(), Some(max - 5));
        offline_tick(&mut run);
        assert_eq!(run.sync_word(0), Some(SyncState::Stopped));
        run.play(Command::Damage(0, 4));
        offline_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        // Closing warns, and names who: the change has not gone anywhere.
        assert_eq!(run.stranded_names(), vec![name.clone()]);
        assert!(run.pending_sync());
        assert_eq!(run.pending_sync_names(), vec![name]);
        assert!(
            run.close_block().is_none(),
            "no session must not trap the run"
        );

        let undo = run.step_count();
        reconnect(&mut run);
        assert_eq!(run.sync_word(0), Some(SyncState::FirstRead));
        // A sheet update ends a notice from before it.
        run.notice = Some("Undo for Damage stops here.".into());
        read_sheet(&mut run, max, 5);

        // The DM's number stands, the choice is theirs, and nothing was blamed on the sheet.
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.sync_word(0), Some(SyncState::Conflict));
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["hp"]);
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 9);
        assert!(
            run.notice.is_none(),
            "a sheet update ends an earlier notice: {:?}",
            run.notice
        );
        assert_eq!(run.step_count(), undo, "undo is kept");
        assert!(
            run.close_block().is_some(),
            "while it is open, closing waits"
        );
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
    }
    #[test]
    fn a_change_not_yet_sent_when_the_session_ends_is_kept_too() {
        let (mut run, name, max) = matched_with_sheet(5);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        assert_eq!(
            run.row(0).combat_values["hp"]["removedHitPoints"],
            5,
            "what is saved as the match is what the sheet confirmed, never the unsent 9"
        );
        offline_tick(&mut run);
        assert_eq!(run.stranded_names(), vec![name]);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_run_keeps_its_encounter_and_says_how_it_stands() {
        let dir = tempfile::tempdir().unwrap();
        let (campaign, encounter) = (Uuid::new_v4(), Uuid::new_v4());
        let mut run = started_run_in(dir.path(), campaign);
        run.source = encounter;
        run.save_step(SaveMove::Edit);
        run.save().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(saved[0].source, encounter);
        assert_eq!(saved[0].standing, Standing::Unfinished);
        assert_eq!(saved[0].id, Some(run.id));
        assert!(saved[0].label.contains("Round 1 · Paused"));

        // The outcome can look exactly like a round in a saved row.
        run.play(Command::End("Round 5 · Party won".into()));
        run.save().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(saved[0].standing, Standing::Ended);
        assert!(
            saved[0]
                .label
                .starts_with("Round 5 · Party won · Ended · Round 1")
        );
        assert_eq!(saved[0].state_words(true), "Ended · Round 1");
        let live = run.live_info().unwrap();
        assert_eq!(live.standing, Standing::Ended);
        assert_eq!(live.state_words(false), "Ended · Round 1");
    }

    /// With no connection, nothing was ever confirmed, so these values are only in this file.
    #[test]
    fn a_delete_knows_about_changes_that_never_reached_dnd_beyond() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = run();
        linked(&mut run, 0, "1");
        run.keep_party_synced();
        for index in 0..3 {
            run.play(Command::Initiative(index, Some(10)));
        }
        run.play(Command::Begin);
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let name = run.row(0).name.clone();
        assert!(run.live_info().unwrap().unsent.is_empty(), "nothing yet");

        run.play(Command::Damage(0, 1));
        run.play(Command::Damage(1, 1));
        run.save().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(saved[0].unsent, vec![name], "only the linked participant");
    }

    /// Another campaign can share the folder, so its file is not this campaign's to change.
    #[test]
    fn a_file_this_campaign_cannot_open_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let other = Uuid::new_v4();
        let started = started_run_in(dir.path(), other);
        let campaign = Uuid::new_v4();
        assert!(Run::open(started.path().unwrap(), campaign).is_err());
        // #1165: beside it, a file that is no run at all, and one the system does not give.
        fs::write(dir.path().join("initiative-backup.json"), "{}").unwrap();
        fs::create_dir(dir.path().join("folder.json")).unwrap();
        let folder = Run::list(dir.path(), campaign).unwrap();
        assert!(
            folder.runs.is_empty(),
            "a file that does not read is no run row"
        );
        let unread: Vec<_> = folder
            .unread
            .iter()
            .map(|file| (&*file.name, &*file.words))
            .collect();
        let name =
            |path: &std::path::Path| path.file_name().unwrap().to_string_lossy().into_owned();
        let run = folder
            .unread
            .iter()
            .find(|file| !["initiative-backup.json", "folder.json"].contains(&&*file.name))
            .expect("the other campaign's run");
        let run_name = name(&run.path);
        let not_a_run = |name: &str| {
            format!(
                "Splat cannot read {name} in the run folder as a run of this campaign. Whether it \
                 holds an unfinished fight is unknown."
            )
        };
        let mut expected =
            vec![
            (
                "folder.json".to_owned(),
                "Splat cannot open folder.json in the run folder. Whether it holds an unfinished \
                 fight is unknown."
                    .to_owned(),
            ),
            ("initiative-backup.json".to_owned(), not_a_run("initiative-backup.json")),
            (run_name.clone(), not_a_run(&run_name)),
        ];
        expected.sort();
        let mut unread: Vec<_> = unread
            .into_iter()
            .map(|(name, words)| (name.to_owned(), words.to_owned()))
            .collect();
        unread.sort();
        assert_eq!(
            unread, expected,
            "each file's base name and a short sentence, no more"
        );
        assert_eq!(
            &*run.detail,
            format!("{run_name}: Unsupported run version or wrong campaign."),
            "the reader's whole reason is the detail"
        );
    }

    #[test]
    fn a_deleted_run_comes_back_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let run = started_run_in(dir.path(), campaign);
        let path = run.path().unwrap().to_path_buf();
        let before = fs::read(&path).unwrap();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;

        let deleted = DeletedRun::delete(&saved[0]).unwrap();
        assert!(Run::list(dir.path(), campaign).unwrap().runs.is_empty());

        deleted.restore().unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            time,
            "the Undo keeps the run's saved time"
        );
        assert!(
            deleted.restore().is_err(),
            "a file now in its place stays as it is"
        );

        // R1: the delete checks the file against the row the list drew, not a read at the click.
        // A sync after the list's read stays, although its bytes are on disk at the click.
        let listed = Run::list(dir.path(), campaign).unwrap().runs;
        fs::write(&path, b"A synced line").unwrap();
        assert_eq!(
            DeletedRun::delete(&listed[0]).err().as_deref(),
            Some("The saved run changed on disk. Nothing was deleted."),
            "r1-refused"
        );
        assert_eq!(fs::read(&path).unwrap(), b"A synced line", "r1-synced-kept");
    }

    pub(super) fn started_run_in(directory: &Path, campaign: Uuid) -> Run {
        let mut run = run();
        for index in 0..3 {
            run.play(Command::Initiative(index, Some(10)));
        }
        run.play(Command::Begin);
        run.configure_storage(campaign, directory, Initiative::default())
            .unwrap();
        run
    }

    /// Through the file, as a close and reopen does. Anything only in memory is gone.
    fn close_and_reopen(run: &mut Run, campaign: Uuid) -> Run {
        run.save_step(SaveMove::Edit);
        run.save().unwrap();
        Run::open(run.path().unwrap(), campaign).unwrap()
    }
    fn stored(run: &mut Run, dir: &std::path::Path) -> Uuid {
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, dir, Initiative::default())
            .unwrap();
        campaign
    }
    fn first_sync(run: &mut Run, max: i64, damage: i64) {
        run.syncs.entry(0).or_default().start();
        connected_tick(run);
        read_sheet(run, max, damage);
    }
    #[test]
    fn damage_before_the_first_read_is_kept_as_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.row(0).max_hp.unwrap();
        run.play(Command::Damage(0, 4));
        let hp = run.row(0).hp();
        // Sync party, with no match yet: the run's starting values are the comparison.
        let campaign = stored(&mut run, dir.path());
        let mut in_memory = close_and_reopen(&mut run, campaign);
        first_sync(&mut run, max, 0);
        assert_eq!(run.row(0).hp(), hp);
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["hp"]);
        // The same after a close and reopen, because the starting values are saved.
        first_sync(&mut in_memory, max, 0);
        assert_eq!(in_memory.row(0).hp(), hp);
        assert_eq!(in_memory.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_first_sync_with_no_change_is_ordinary_and_names_what_it_replaced() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.row(0).max_hp.unwrap();
        let hp = run.row(0).hp().unwrap();
        first_sync(&mut run, max, 5);
        assert_eq!(run.row(0).hp(), Some(max - 5));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
        let notice = run.notice.clone().unwrap();
        let change = format!("HP {hp} → {}", max - 5);
        assert!(notice.contains(&change), "{notice}");
        assert!(run.state().log.iter().any(|line| line.contains(&change)));
    }
    #[test]
    fn unsent_when_the_session_ends_then_closed_still_asks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, name, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        offline_tick(&mut run);
        assert_eq!(
            run.unsent_players().next().map(|(i, _)| i),
            Some(0),
            "unsent sheet row"
        );
        assert_eq!(run.stranded_names(), vec![name], "the dialog's promise");

        let mut reopened = close_and_reopen(&mut run, campaign);
        assert_eq!(reopened.row(0).combat_values["hp"]["removedHitPoints"], 5);
        first_sync(&mut reopened, max, 5);
        assert_eq!(reopened.row(0).hp(), Some(max - 9));
        assert_eq!(reopened.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[track_caller]
    fn damage_during_disconnect(run: &mut Run, damage: i64) {
        offline_tick(run);
        run.play(Command::Damage(0, damage));
        offline_tick(run);
        reconnect(run);
    }

    #[test]
    fn an_open_conflict_survives_stop_sync_and_a_close() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, name, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.sync_word(0), Some(SyncState::Conflict));

        // Stop sync lifts the close block, so the close now says what it leaves.
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        assert!(run.close_block().is_none());
        assert_eq!(run.stranded_names(), vec![name]);

        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 5);
        assert_eq!(reopened.row(0).hp(), Some(max - 9));
        assert_eq!(reopened.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn an_open_conflict_is_found_again_after_an_app_close_or_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 2);
        assert_eq!(run.sync_word(0), Some(SyncState::Conflict));
        // As last saved, with sync still on: nothing else is written at a crash.
        run.keep_party_synced();
        let mut reopened = close_and_reopen(&mut run, campaign);
        assert!(reopened.keeps_party_synced());
        connected_tick(&mut reopened);
        read_sheet(&mut reopened, max, 2);
        assert_eq!(reopened.row(0).hp(), Some(max - 9));
        assert_eq!(reopened.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_close_with_no_change_reads_as_usual_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 8);
        assert_eq!(reopened.row(0).hp(), Some(max - 8));
        assert!(reopened.syncs()[&0].conflict_keys().is_empty());
    }
    #[test]
    fn a_conflict_choice_is_a_named_undo_step() {
        let (mut run, _, max) = matched_with_sheet(5);
        offline_tick(&mut run);
        run.play(Command::Damage(0, 4));
        run.play(Command::Next);
        offline_tick(&mut run);
        reconnect(&mut run);
        read_sheet(&mut run, max, 2);
        run.syncs.get_mut(&0).unwrap().use_remote("hp");
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 2));
        assert!(run.undo_label().contains("D&D Beyond"));
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 9);
        assert!(!run.undo_label().contains("D&D Beyond"));
        let cursor = run.state().cursor;
        run.undo();
        assert_ne!(run.state().cursor, cursor, "the prior turn step remains");
    }
    #[test]
    fn a_sync_panel_choice_keeps_earlier_steps() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.play(Command::Next);
        connected_tick(&mut run);
        let count = run.step_count();
        run.syncs.get_mut(&0).unwrap().set_group(
            "hp",
            serde_json::json!({"removedHitPoints": 8, "temporaryHitPoints": 0}),
        );
        connected_tick(&mut run);
        assert_eq!(run.step_count(), count + 1);
        assert!(run.undo_label().contains("D&D Beyond"));
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 5));
    }
    #[test]
    fn a_named_step_undoes_as_before_with_sync_on() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        assert_eq!(
            run.undo_label(),
            format!("Undo: 4 damage to {}", run.row(0).name)
        );
        // The conditions come back in the sheet's order, which is no change.
        run.play(Command::Condition(0, "prone".into()));
        run.play(Command::Condition(0, "Blinded".into()));
        connected_tick(&mut run);
        connected_tick(&mut run);
        assert!(!run.steps.is_empty(), "the DM's own steps stay");
        run.undo();
        run.undo();
        run.undo();
        connected_tick(&mut run);
        // Named, chosen by the DM, and sent as an ordinary edit.
        assert_eq!(run.row(0).hp(), Some(max - 5));
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 5);
    }
    #[test]
    fn undo_after_a_stop_keeps_what_the_sheet_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 9);
        assert_eq!(run.row(0).combat_values["hp"]["removedHitPoints"], 9);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        // Undo takes the step back from the run. The sheet still holds 9.
        run.undo();
        assert_eq!(run.row(0).hp(), Some(max - 5));
        assert_eq!(run.row(0).combat_values["hp"]["removedHitPoints"], 9);
        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 9);
        assert_eq!(reopened.row(0).hp(), Some(max - 5));
        assert!(
            reopened.syncs()[&0]
                .conflict_keys()
                .contains(&"hp".to_owned())
        );
    }
    /// A sheet given in full. Poisoned is id 11, Prone is id 12, in D&D Beyond's own fields.
    fn sheet(damage: i64, conditions: &[u64]) -> serde_json::Value {
        serde_json::json!({
            "id": 11, "canEdit": true, "removedHitPoints": damage, "temporaryHitPoints": 0,
            "deathSaves": {"successCount": 0, "failCount": 0},
            "conditions": conditions.iter().map(|id| serde_json::json!({"id": id})).collect::<Vec<_>>(),
            "spellSlots": [{"level": 1, "used": 1}],
        })
    }
    fn read_full_sheet(run: &mut Run, max: i64, sheet: &serde_json::Value) {
        run.syncs
            .get_mut(&0)
            .unwrap()
            .simulate_sheet(11, max, sheet);
        connected_tick(run);
    }
    fn matched_with_conditions(conditions: &[u64]) -> (Run, i64) {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.row(0).max_hp.unwrap();
        run.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_full_sheet(&mut run, max, &sheet(5, conditions));
        run.notice = None;
        (run, max)
    }
    #[track_caller]
    fn assert_condition_conflict(run: &Run, condition: &str, present: bool) {
        let conditions = &run.row(0).conditions;
        assert_eq!(
            conditions.iter().any(|c| c == condition),
            present,
            "{condition} in {conditions:?}"
        );
        let conflicts = run.syncs()[&0].conflict_keys();
        assert!(
            conflicts.iter().any(|key| key == "conditions"),
            "expected a condition conflict, found {conflicts:?}"
        );
    }

    #[test]
    fn a_condition_recorded_while_stopped_survives_a_close_as_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, max) = matched_with_conditions(&[]);
        let campaign = stored(&mut run, dir.path());
        offline_tick(&mut run);
        run.play(Command::Condition(0, "Prone".into()));
        offline_tick(&mut run);
        assert!(!run.stranded_names().is_empty());
        let mut reopened = close_and_reopen(&mut run, campaign);
        reopened.syncs.entry(0).or_default().start();
        connected_tick(&mut reopened);
        read_full_sheet(&mut reopened, max, &sheet(5, &[]));
        assert_condition_conflict(&reopened, "Prone", true);
    }
    #[test]
    fn a_condition_recorded_before_the_first_read_is_kept_as_a_conflict() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.row(0).max_hp.unwrap();
        run.play(Command::Condition(0, "Prone".into()));
        run.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_full_sheet(&mut run, max, &sheet(0, &[]));
        assert_condition_conflict(&run, "Prone", true);
    }
    #[test]
    fn removing_a_condition_the_sheet_holds_is_kept_too() {
        let (mut run, max) = matched_with_conditions(&[11]);
        let held = run
            .row(0)
            .conditions
            .iter()
            .position(|c| c == "Poisoned")
            .unwrap();
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::RemoveCondition(0, held));
        connected_tick(&mut run);
        reconnect(&mut run);
        read_full_sheet(&mut run, max, &sheet(5, &[11]));
        assert_condition_conflict(&run, "Poisoned", false);
    }
    #[test]
    fn a_sheet_update_names_conditions_and_temp_hp_from_what_to_what() {
        let (mut run, max) = matched_with_conditions(&[11]);
        let mut update = sheet(5, &[12]);
        update["temporaryHitPoints"] = 4.into();
        read_full_sheet(&mut run, max, &update);
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("Poisoned removed"), "{notice}");
        assert!(notice.contains("Prone added"), "{notice}");
        assert!(notice.contains("temp HP 0 → 4"), "{notice}");
        assert!(
            run.state()
                .log
                .iter()
                .any(|line| line.contains("Prone added"))
        );
        // F2: one entry holds a condition and its count. A sheet that keeps the condition
        // keeps its count; one that adds a condition starts it with none; one that removes it
        // removes both, and says what went.
        run.play(Command::Condition(0, "Prone 7 rounds".into()));
        let mut update = sheet(5, &[12, 5]);
        update["temporaryHitPoints"] = 4.into();
        read_full_sheet(&mut run, max, &update);
        assert_eq!(run.row(0).conditions, vec!["Frightened", "Prone 7"]);
        let mut update = sheet(5, &[5]);
        update["temporaryHitPoints"] = 4.into();
        read_full_sheet(&mut run, max, &update);
        assert_eq!(run.row(0).conditions, vec!["Frightened"]);
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("Prone, 7 rounds left removed"), "{notice}");
        assert!(
            run.state()
                .log
                .iter()
                .any(|line| line.contains("Prone, 7 rounds left removed"))
        );
        // A sheet that changes Exhaustion's level keeps its one entry and its time.
        run.fixture_row(0).conditions = vec![Condition::read("Exhaustion (2) 10 rounds")];
        let values = BTreeMap::from([("conditions".into(), serde_json::json!({"4": 3}))]);
        apply_sheet_values(&mut run.fixture_state().participants[0], &values, None);
        assert_eq!(run.row(0).conditions, vec!["Exhaustion (3) 10"]);
        // A sheet that brings a character up from 0 HP starts their death saves over,
        // even while the sheet still holds the old ones; at 0 HP its saves stand.
        let values = |removed: i64| {
            BTreeMap::from([
                (
                    "hp".into(),
                    serde_json::json!({"removedHitPoints": removed}),
                ),
                (
                    "death".into(),
                    serde_json::json!({"successCount": 1, "failCount": 2}),
                ),
            ])
        };
        let p = &mut run.fixture_state().participants[0];
        apply_sheet_values(p, &values(max), Some(max));
        assert_eq!((p.hp(), p.successes, p.failures), (Some(0), 1, 2));
        apply_sheet_values(p, &values(5), Some(max));
        assert_eq!((p.hp(), p.successes, p.failures), (Some(max - 5), 0, 0));
        // The same update at the next tick gives the same result: the old saves stay gone.
        apply_sheet_values(p, &values(5), Some(max));
        assert_eq!((p.hp(), p.successes, p.failures), (Some(max - 5), 0, 0));
    }
    #[test]
    fn a_spell_slot_not_sent_asks_after_a_restart_of_sync_and_a_close_says_it_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, max) = matched_with_conditions(&[]);
        let name = run.row(0).name.clone();
        let campaign = stored(&mut run, dir.path());
        let mut slots = run.syncs()[&0].values()["slots"].clone();
        slots["level1"] = 2.into();
        run.syncs.get_mut(&0).unwrap().set_group("slots", slots);
        assert_eq!(
            run.unsent_only_here_names(),
            std::slice::from_ref(&name),
            "before sending"
        );
        offline_tick(&mut run);
        // A close would lose it, and the dialog says so.
        assert_eq!(run.unsent_only_here_names(), std::slice::from_ref(&name));
        // Within the session it is not dropped: the next first read asks.
        reconnect(&mut run);
        assert!(
            run.pending_sync(),
            "waiting for the first read still risks the slot"
        );
        assert!(!run.closes_without_asking());
        assert_eq!(run.unsent_only_here_names(), std::slice::from_ref(&name));
        read_full_sheet(&mut run, max, &sheet(5, &[]));
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["slots"]);
        assert_eq!(run.unsent_only_here_names(), [name], "an active conflict");
        assert_eq!(run.syncs()[&0].values()["slots"]["level1"], 2);
        // Losing write permission cannot turn a slot edit into a saved value.
        let mut read_only = sheet(5, &[]);
        read_only["canEdit"] = false.into();
        read_full_sheet(&mut run, max, &read_only);
        assert!(run.syncs()[&0].read_only());
        assert_eq!(run.syncs()[&0].values()["slots"]["level1"], 2);
        assert!(run.sync_loss().is_some(), "the slot would still be lost");
        assert!(!run.closes_without_asking());
        // A reopened run has no such value, and no claim is made for it.
        let reopened = close_and_reopen(&mut run, campaign);
        assert!(reopened.unsent_only_here_names().is_empty());
    }
    #[test]
    fn an_absent_participant_needs_no_initiative_to_begin() {
        let mut run = run();
        run.play(Command::Initiative(1, Some(14)));
        run.play(Command::Initiative(2, Some(9)));
        assert!(
            run.apply(Command::Begin).is_err(),
            "still here, so a roll is due"
        );
        assert_eq!(
            run.state().order,
            vec![1, 2, 0],
            "setup keeps the order sorted"
        );
        run.play(Command::Presence(0, false));
        run.play(Command::Begin);
        // Last in the order, and no turn is theirs while they are away.
        assert_eq!(run.state().order, vec![1, 2, 0]);
        assert_eq!(run.current(), Some(1));
        run.play(Command::Next);
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        assert_eq!(run.state().round, 2);
    }
    #[test]
    fn someone_back_with_no_initiative_is_last_until_the_dm_sets_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        run.play(Command::Initiative(1, Some(14)));
        run.play(Command::Initiative(2, Some(9)));
        run.play(Command::Presence(0, false));
        run.play(Command::Begin);
        run.play(Command::Next);
        run.play(Command::Presence(0, true));
        assert!(run.last_log().contains("no initiative"));
        // A run in this state saves and opens.
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        assert_eq!(run.row(0).initiative, None);
        // Their turn comes last, with no ruling on where they should be.
        run.play(Command::Next);
        assert_eq!(run.current(), Some(0));
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        // The DM sets it: they take their place, and the current turn stays current.
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(run.state().order, vec![1, 0, 2]);
        assert_eq!(run.current(), Some(1));
        // Once only, and a named step.
        assert!(run.apply(Command::Initiative(0, None)).is_err());
        assert!(run.undo_label().contains("initiative"));
        run.undo();
        assert_eq!(run.state().order, vec![1, 2, 0]);
        assert_eq!(run.row(0).initiative, None);
    }
    #[test]
    fn a_maximum_the_sheet_decides_is_refused_with_the_reason_not_replaced() {
        let (mut run, _, max) = matched_with_sheet(5);
        let hp = run.row(0).hp();
        let refused = run
            .apply(Command::Health(0, hp, Some(max + 8)))
            .unwrap_err();
        assert_eq!(refused, MAX_FROM_SHEET);
        assert_eq!(run.row(0).max_hp, Some(max));
        // Current HP can still be corrected, and it goes out as an edit.
        run.play(Command::Health(0, Some(max - 7), Some(max)));
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 7));
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 7);
        // In Setup, a creature's HP choice reaches a row whose sheet decides its maximum: the
        // menu's reason and the step's refusal are the same, and no row changes.
        let mut run = super::tests::run();
        linked(&mut run, 0, "11");
        run.fixture_row(0).npc = true;
        run.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_sheet(&mut run, 30, 0);
        let rows = |run: &Run| {
            run.state()
                .participants
                .iter()
                .map(|p| (p.hp(), p.max_hp, p.hp_by))
                .collect::<Vec<_>>()
        };
        let before = rows(&run);
        assert_eq!(before[0].1, Some(30), "the sheet's maximum");
        for by in [start::HpBy::Average, start::HpBy::Rolled] {
            assert_eq!(
                run.hp_choice_refusal(1, by).as_deref(),
                Some(MAX_FROM_SHEET),
                "the menu says why"
            );
            assert_eq!(
                run.apply(Command::HpBy(1, by)).unwrap_err(),
                MAX_FROM_SHEET,
                "the step refuses"
            );
            assert_eq!(rows(&run), before, "and no row changes");
        }
    }
    #[test]
    fn a_maximum_set_while_sync_was_off_is_replaced_only_with_a_message() {
        let (mut run, _, max) = matched_with_sheet(0);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Health(0, Some(max + 3), Some(max + 8)));
        connected_tick(&mut run);
        assert_eq!(run.row(0).max_hp, Some(max + 8), "kept while off");
        reconnect(&mut run);
        read_sheet(&mut run, max, 0);
        // The sheet cannot hold it, so nothing is sent: it stands, and the words say what went.
        assert_eq!(run.row(0).max_hp, Some(max));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 0);
        let notice = run.notice.clone().unwrap();
        assert!(
            notice.contains(&format!("maximum HP {} → {max}", max + 8)),
            "{notice}"
        );
        assert!(
            notice.contains(&format!("HP {} → {max}", max + 3)),
            "{notice}"
        );
        assert!(
            run.state()
                .log
                .iter()
                .any(|line| line.contains("maximum HP"))
        );
    }
    #[test]
    fn a_change_to_the_maximum_alone_still_says_so() {
        let (mut run, _, max) = matched_with_sheet(0);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Health(0, Some(max), Some(max + 8)));
        let correction = run.undo_label();
        connected_tick(&mut run);
        reconnect(&mut run);
        read_sheet(&mut run, max, 0);
        assert_eq!(run.row(0).hp(), Some(max));
        let notice = run.notice.clone().unwrap();
        assert!(
            notice.contains(&format!("maximum HP {} → {max}", max + 8)),
            "{notice}"
        );
        assert!(
            step_labels(&run)
                .iter()
                .all(|label| format!("Undo: {label}") != correction),
            "the stale maximum correction is removed"
        );
        while !run.steps.is_empty() {
            run.undo();
            assert_eq!(run.row(0).max_hp, Some(max));
        }
    }
    #[test]
    fn hp_above_the_sheets_maximum_never_sends_a_negative_value() {
        let (mut run, _, max) = matched_with_sheet(5);
        connected_tick(&mut run);
        // However it got there: an older step, for one.
        run.fixture_row(0).set_hp(Some(max + 3));
        connected_tick(&mut run);
        let removed = run.syncs()[&0].values()["hp"]["removedHitPoints"]
            .as_i64()
            .unwrap();
        assert_eq!(removed, 0);
        // And not in a conflict held at a first read.
        let (mut run, _, max) = matched_with_sheet(5);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.fixture_row(0).set_hp(Some(max + 3));
        run.fixture_row(0).max_hp = Some(max + 3);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        for group in run.syncs()[&0].values().values() {
            assert!(
                group["removedHitPoints"].as_i64().unwrap_or(0) >= 0,
                "{group}"
            );
        }
    }
    #[test]
    fn the_undo_notice_clears_on_the_next_run_action() {
        let (mut run, _, max) = matched_with_sheet(5);
        read_sheet(&mut run, max, 8);
        assert!(run.notice.as_ref().unwrap().contains("Undo for "));
        assert!(run.undo_stopped(), "plain Undo gives this reason on hover");
        assert!(
            run.empty_undo_reason().contains(&run.row(0).name),
            "the boundary names the sheet"
        );
        run.next_turn();
        run.play(Command::Damage(0, 1));
        assert!(
            run.notice.is_none(),
            "the Log keeps the sheet update after a new action"
        );
    }
    #[test]
    fn the_existing_controls_settle_a_reconnect_conflict() {
        // Keep Splat values: the DM's number goes out as an ordinary edit.
        let (mut run, _, max) = matched_with_sheet(5);
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 5);
        run.syncs.get_mut(&0).unwrap().keep_local("hp");
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
        assert!(run.syncs()[&0].dirty(), "it still has to go to the sheet");
        assert_eq!(run.sync_word(0), Some(SyncState::Pending));

        // Use D&D Beyond values: the sheet's number replaces it, because the DM said so.
        let (mut run, _, max) = matched_with_sheet(5);
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 2);
        run.syncs.get_mut(&0).unwrap().use_remote("hp");
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 2));
        assert!(!run.syncs()[&0].dirty());
    }
    #[test]
    fn with_no_change_since_the_last_match_the_first_read_is_ordinary() {
        let (mut run, _, max) = matched_with_sheet(5);
        offline_tick(&mut run);
        assert!(run.stranded_names().is_empty(), "nothing to warn about");
        reconnect(&mut run);
        read_sheet(&mut run, max, 8);
        assert_eq!(run.row(0).hp(), Some(max - 8));
        assert_ne!(run.sync_word(0), Some(SyncState::Conflict));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
        let notice = run.notice.clone().unwrap();
        assert!(
            notice.contains("From D&D Beyond")
                && notice.contains(&format!("HP {} → {}", max - 5, max - 8)),
            "{notice}"
        );
        assert!(!notice.contains("changed on D&D Beyond"), "{notice}");
    }
    #[test]
    fn a_change_the_sheet_already_has_is_not_a_conflict() {
        let (mut run, _, max) = matched_with_sheet(5);
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 9);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
    }
    #[test]
    fn a_change_made_after_stopping_sync_by_hand_is_kept_too() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn after_a_restart_a_change_since_the_saved_values_is_kept() {
        let (mut run, _, max) = matched_with_sheet(5);
        let values = run.row(0).combat_values.clone();
        assert!(!values.is_empty(), "the run saves what it last matched");
        // As a saved run comes back: no sync yet, and it waits for a session.
        run.syncs.clear();
        run.keep_party_synced();
        offline_tick(&mut run);
        run.play(Command::Damage(0, 4));
        offline_tick(&mut run);
        connected_tick(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.syncs()[&0].conflict_keys(), vec!["hp"]);

        // No change while it was away: the read is the ordinary one.
        let (mut run, _, max) = matched_with_sheet(5);
        run.syncs.clear();
        run.keep_party_synced();
        connected_tick(&mut run);
        read_sheet(&mut run, max, 8);
        assert_eq!(run.row(0).hp(), Some(max - 8));
        assert!(run.syncs()[&0].conflict_keys().is_empty());
    }
    #[test]
    fn a_sync_stopped_as_a_duplicate_does_not_hide_stop_sync() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "11");
        let mut on = crate::combat_sync::CombatSync::default();
        on.start();
        run.syncs.insert(0, on);
        let mut stopped = crate::combat_sync::CombatSync::default();
        stopped.error = Some("Another participant is already syncing this character.".into());
        run.syncs.insert(1, stopped);
        assert!(matches!(
            run.party_sync_plan(),
            PartySync::Stop(ref stop) if stop == &vec![0]
        ));
    }
    #[test]
    fn shared_rolls_are_quiet_but_an_independent_equal_total_needs_a_ruling() {
        let mut run = run();
        run.fixture_row(0).npc = false;
        run.play(Command::Initiative(0, Some(19)));
        run.fixture_state().random = Random::controlled([10]);
        run.play(Command::RollNpcs(Grouping::Identical));
        assert_eq!(run.tied_count(), 0);
        assert_eq!(run.row(1).shared_roll, run.row(2).shared_roll);
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let mut reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(reopened.tied_count(), 0);
        reopened.play(Command::Initiative(0, Some(12)));
        assert_eq!(reopened.tied_count(), 3);
        let first = reopened.state().order[0];
        assert_eq!(
            reopened.setup_tie_directions_at(first, 0),
            Some((0, None, Some(1))),
            "the first tied row can move down"
        );
        reopened.play(Command::Initiative(1, Some(12)));
        assert!(reopened.row(1).shared_roll.is_none());
        reopened.undo();
        assert!(reopened.row(1).shared_roll.is_some());
    }

    #[test]
    fn an_open_run_reports_when_its_file_was_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        run.configure_storage(Uuid::new_v4(), dir.path(), Initiative::default())
            .unwrap();
        let info = run.live_info().unwrap();
        let saved_at = info.saved_at.expect("the open row must have a save time");
        assert_eq!(saved_time(saved_at, crate::hermetic::now()).0, "just now");
    }

    #[test]
    fn recovery_copies_keep_the_name_and_number_each_copy() {
        for changed in [false, true] {
            let (dir, mut run, _, _, campaign) = run_with_changed_file();
            let name = run.name.clone();
            run.save_as_new_run().unwrap();
            let first = run.path().unwrap().to_path_buf();
            let mut bytes = fs::read(&first).unwrap();
            let id = run.id;
            assert_eq!(run.name, name);
            assert!(run.live_info().unwrap().label.starts_with("Copy 1 · "));
            if changed {
                bytes.push(b'\n');
                fs::write(&first, &bytes).unwrap();
                run.play(Command::Damage(0, 1));
                assert!(run.save().is_err());
            }
            run.save_as_new_run().unwrap();
            assert_eq!(run.name, name);
            assert_ne!(run.path().unwrap(), first);
            assert_eq!(fs::read(first).unwrap(), bytes);
            let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
            assert_eq!(reopened.name, name);
            assert!(reopened.live_info().unwrap().label.starts_with("Copy 2 · "));
            if changed {
                let rows = Run::list(dir.path(), campaign).unwrap().runs;
                let preserved = rows.iter().find(|row| row.id == Some(id)).unwrap();
                assert!(
                    preserved.label.starts_with("Copy 1 · Changed on disk · "),
                    "{}",
                    preserved.label
                );
            }
        }
    }

    #[test]
    fn iter_3_b_exhaustion_undo_names_both_levels_and_restores_them() {
        let mut run = run();
        run.play(Command::Condition(0, "Exhaustion (2)".into()));
        for (old, new) in [(2, 3), (3, 1), (1, 0)] {
            let command = if new == 0 {
                Command::RemoveCondition(0, 1)
            } else {
                Command::Several(vec![
                    Command::RemoveCondition(0, 1),
                    Command::Condition(0, format!("Exhaustion ({new})")),
                ])
            };
            let expected = format!("exhaustion {old} → {new} on {}", run.row(0).name);
            assert_eq!(run.describe_named(&command).0, expected);
            run.apply(command).unwrap();
            run.undo();
            assert_eq!(
                run.row(0).conditions,
                vec!["Poisoned".to_owned(), format!("Exhaustion ({old})")]
            );
            if new > 0 {
                run.play(Command::Several(vec![
                    Command::RemoveCondition(0, 1),
                    Command::Condition(0, format!("Exhaustion ({new})")),
                ]));
            }
        }
    }

    #[test]
    fn npc_rolls_follow_campaign_grouping_and_never_change_player_initiative() {
        use Grouping::*;

        let mut roster = guards();
        roster[0].npc = false;
        roster[2].side = "rivals".into();
        roster[2].initiative_group = Some("wave".into());
        let mut beast_row = Participant::new(
            "slot3".into(),
            "enemies".into(),
            beast(),
            &Mapping::new(),
            true,
        )
        .unwrap();
        beast_row.initiative_group = Some("wave".into());
        roster.push(beast_row);

        // The Guards share a stat block. Only the first Guard shares the Beast's side,
        // and only the second Guard shares its explicit group.
        for (grouping, faces, expected) in [
            (Individual, &[10, 7, 15][..], [19, 12, 9, 14]),
            (Identical, &[10, 7][..], [19, 12, 12, 6]),
            (BySide, &[10, 7][..], [19, 12, 9, 12]),
            (Explicit, &[10, 7][..], [19, 12, 9, 9]),
        ] {
            let mut run = Run::new(
                Uuid::new_v4(),
                "Ambush".into(),
                roster.clone(),
                String::new(),
            )
            .unwrap();
            run.play(Command::Initiative(0, Some(19)));
            run.fixture_state().random = Random::controlled(faces.iter().copied());
            let before = serde_json::to_value(run.state()).unwrap();
            assert_eq!(
                run.apply(Command::RollNpcs(grouping)),
                Ok(()),
                "{grouping:?}"
            );
            let totals: Vec<_> = run
                .state()
                .participants
                .iter()
                .map(|p| p.initiative)
                .collect();
            assert_eq!(totals, expected.map(Some), "{grouping:?}");
            run.undo();
            assert_eq!(
                serde_json::to_value(run.state()).unwrap(),
                before,
                "Undo restores the order, totals and dice for {grouping:?}"
            );
        }
    }

    #[test]
    fn npc_initiative_and_hp_choices_and_tags_survive_saving() {
        // A creature group by its score: 10 + its bonus for every row of it, and Roll NPCs
        // keeps the score; by roll again, one roll for the group.
        let mut run = super::tests::run();
        run.fixture_row(0).npc = false;
        run.fixture_row(0).initiative = Some(19);
        run.fixture_state().random = Random::controlled([3, 3, 3, 15]);
        run.play(Command::InitiativeBy(1, start::InitiativeBy::Score));
        let rows = |run: &Run| {
            run.state()
                .participants
                .iter()
                .map(|p| (p.initiative, p.initiative_by))
                .collect::<Vec<_>>()
        };
        let score = (Some(12), start::InitiativeBy::Score);
        assert_eq!(
            rows(&run)[1..],
            [score, score],
            "every row of the creature takes its score"
        );
        assert_eq!(run.undo_label(), "Undo: initiative by score for Guard 2");
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(rows(&run)[1..], [score, score], "Roll NPCs keeps the score");
        assert_eq!(rows(&run)[0].0, Some(19), "and the player's total");
        run.play(Command::InitiativeBy(2, start::InitiativeBy::Roll));
        let rolled = (Some(5), start::InitiativeBy::Roll);
        assert_eq!(
            rows(&run)[1..],
            [rolled, rolled],
            "by roll, one roll for the group"
        );
        // HP rolled from the stat block's dice, each row its own roll; the average again.
        run.fixture_state().random = Random::controlled([1, 2, 3, 8, 8, 8]);
        run.play(Command::HpBy(1, start::HpBy::Rolled));
        let hp = |run: &Run| {
            run.state().participants[1..]
                .iter()
                .map(|p| (p.hp(), p.max_hp, p.hp_by))
                .collect::<Vec<_>>()
        };
        let by = start::HpBy::Rolled;
        assert_eq!(
            hp(&run),
            [(Some(13), Some(13), by), (Some(31), Some(31), by)],
            "each row rolls 3d8 + 7"
        );
        assert!(
            run.last_log().contains("HP rolled from 3d8 + 7"),
            "{:?}",
            run.state().log.last()
        );
        // The run keeps the tag and the choices.
        run.play(Command::Tag(1, "  red   base ".into()));
        assert_eq!(run.row(1).tag, "red base");
        assert!(
            run.apply(Command::Tag(1, "x".repeat(start::TAG_LIMIT + 1)))
                .is_err()
        );
        // Saved on the score (not the read default), and with rolled HP.
        run.play(Command::InitiativeBy(1, start::InitiativeBy::Score));
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = run.storage.as_ref().unwrap().path.to_path_buf();
        let reopened = Run::open(&path, campaign).unwrap();
        assert_eq!(hp(&reopened), hp(&run), "the rolled HP stays rolled");
        assert_eq!(rows(&reopened), rows(&run), "the choices are saved");
        // A copy, so this run's own file stays its own: Roll NPCs keeps the saved score.
        let copy = path.with_file_name("Copy.json");
        fs::copy(&path, &copy).unwrap();
        let mut again = Run::open(&copy, campaign).unwrap();
        again.fixture_state().random = Random::controlled([3, 3]);
        again.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(
            rows(&again)[1..],
            [score, score],
            "the saved score stays the score"
        );
        assert_eq!(reopened.row(1).tag, "red base", "the tag is saved");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""hp_by": "rolled""#) && text.contains(r#""tag": "red base""#));
        // A value Splat does not know stops only that file, which stays as it is, and the
        // reason names the file, the participant, the field and the value.
        let mut typo: serde_json::Value = serde_json::from_str(&text).unwrap();
        typo["state"]["participants"][1]["initiative_by"] = "scroe".into();
        let typo_path = path.with_file_name("Scroe.json");
        let typo = serde_json::to_vec_pretty(&typo).unwrap();
        fs::write(&typo_path, &typo).unwrap();
        let why = Run::open(&typo_path, campaign).err().unwrap_or_default();
        let name = &run.row(1).name;
        assert!(
            ["Scroe.json", name.as_str(), "initiative_by", "\"scroe\""]
                .iter()
                .all(|words| why.contains(words)),
            "the reason names the file, {name}, the field and the value: {why}"
        );
        assert_eq!(
            fs::read(&typo_path).unwrap(),
            typo,
            "the file stays as it is"
        );
        run.play(Command::HpBy(2, start::HpBy::Average));
        let by = start::HpBy::Average;
        assert_eq!(
            hp(&run),
            [(Some(20), Some(20), by), (Some(20), Some(20), by)]
        );
        run.undo();
        assert_eq!(
            hp(&run)[0].2,
            start::HpBy::Rolled,
            "Undo takes the choice back"
        );
    }
    #[test]
    fn one_npc_roll_can_use_another_rule_and_the_campaign_rule_stays() {
        let mut run = run();
        run.fixture_row(0).npc = false;
        run.fixture_state().random = Random::controlled([10, 7]);
        assert_eq!(run.initiative().grouping, Grouping::Identical);
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.row(1).initiative, Some(12));
        assert_eq!(run.row(2).initiative, Some(9));
        assert_eq!(run.initiative().grouping, Grouping::Identical);
        assert!(run.last_log().contains("Individually"));
    }
    #[test]
    fn one_amount_on_several_targets_is_one_step_and_half_rounds_down() {
        let mut run = started();
        run.fixture_state()
            .participants
            .iter_mut()
            .for_each(|p| p.temporary_hp = 0);
        let hp: Vec<_> = run.state().participants.iter().map(|p| p.hp()).collect();
        run.page.select_row(0);
        run.page.add_target(1);
        run.page.mark_half(1, true);
        let steps = run.step_count();
        let lines = run.log_len();
        run.apply(run.amount_command(5, super::dock::Act::Damage))
            .unwrap();
        assert_eq!(run.step_count(), steps + 1);
        assert_eq!(run.log_len(), lines + 2);
        assert_eq!(run.row(0).hp(), hp[0].map(|n| (n - 5).max(0)));
        assert_eq!(run.row(1).hp(), hp[1].map(|n| (n - 2).max(0)));
        assert_eq!(
            run.undo_label(),
            "Undo: 5 damage to 2 participants, half for 1"
        );
        run.undo();
        assert_eq!(run.row(0).hp(), hp[0]);
        assert_eq!(run.row(1).hp(), hp[1]);
        // Half is for a save. Healing goes to every target in full.
        run.page.add_target(1);
        run.page.mark_half(1, true);
        match run.amount_command(5, super::dock::Act::Heal) {
            Command::Several(commands) => assert!(
                commands
                    .iter()
                    .all(|command| matches!(command, Command::Heal(_, 5)))
            ),
            _ => panic!("two targets are one step"),
        }
    }
    #[test]
    fn a_turn_that_moves_from_another_page_lets_go_of_the_targets() {
        let mut run = started();
        run.page.add_target(1);
        run.page.mark_half(1, true);
        run.next_turn();
        assert!(run.page.also.is_empty() && run.page.halved.is_empty());
        // Committing a turn also resets the keyboard without any page handler.
        run.step_key_row(-1);
        run.edit_amount("5".into());
        assert_eq!(run.keyboard_mark(), Some(0));
        run.play(Command::Next);
        assert_eq!(run.current(), Some(2));
        assert_eq!(run.key_row(), 2);
        assert!(run.dock.amount.is_empty());
        run.undo();
        run.select(0);
        run.step_key_row(1);
        run.edit_amount("7".into());
        run.redo();
        assert_eq!(run.current(), Some(2));
        assert_eq!(run.page.selected, 2);
        assert_eq!(run.key_row(), 2);
        assert!(run.dock.amount.is_empty());
        // Even if the two meet, one target takes one amount.
        run.page.select_row(1);
        run.page.add_target(1);
        run.page.add_target(0);
        assert_eq!(run.targets().iter().filter(|at| **at == 1).count(), 1);
    }
    #[test]
    fn live_initiative_says_whether_the_place_has_passed() {
        for (total, waits) in [(18, true), (8, false)] {
            let mut run = started();
            run.play(Command::Next);
            let current = run.current();
            run.play(Command::Initiative(0, Some(total)));
            let notice = run.notice.as_deref().unwrap();
            assert!(
                notice.contains(&format!("moved to\u{a0}{total}")),
                "{notice}"
            );
            assert_eq!(notice.contains("acts next round"), waits, "{notice}");
            // It acted at 20, and 8 is still to come in this round.
            assert_eq!(notice.contains("acts again this round"), !waits, "{notice}");
            assert_arrival_wraps(notice);
            assert_eq!(run.current(), current);
        }
    }

    /// The order by participant, and whose turn it is.
    fn turns(run: &Run) -> (Vec<usize>, Option<usize>) {
        (run.state().order.clone(), run.current())
    }

    #[test]
    fn a_change_to_another_row_moves_it_and_keeps_the_turn() {
        let mut run = started();
        run.play(Command::Next);
        // The row below the current one passes it, and acts next round.
        run.play(Command::Initiative(2, Some(18)));
        assert_eq!(turns(&run), (vec![0, 2, 1], Some(1)));
        assert!(run.notice.as_deref().unwrap().contains("acts next round"));
        run.play(Command::Next);
        assert_eq!((run.current(), run.state().round), (Some(0), 2));
        // One undo step takes it back.
        let mut run = self::run();
        begin(&mut run);
        run.play(Command::Initiative(2, Some(18)));
        run.undo();
        assert_eq!(turns(&run), (vec![0, 1, 2], Some(0)));
    }

    #[test]
    fn a_tie_keeps_its_order_unless_the_campaign_uses_the_roster() {
        for (roster_ties, first) in [(true, 0), (false, 1)] {
            let mut run = run();
            run.initiative.roster_ties = roster_ties;
            run.play(Command::Initiative(1, Some(20)));
            run.play(Command::Initiative(0, Some(20)));
            run.play(Command::Initiative(2, Some(10)));
            assert_eq!(
                run.state().order[0],
                first,
                "preview the same winner as Begin"
            );
            let preview = run.state().order.clone();
            run.play(Command::Begin);
            assert_eq!(run.current(), Some(first));
            assert_eq!(run.state().order, preview);
        }
        for (roster_ties, order) in [(false, vec![0, 2, 1]), (true, vec![0, 1, 2])] {
            let mut run = run();
            run.initiative.roster_ties = roster_ties;
            begin(&mut run);
            // The DM put the later roster row first in a tie of their own.
            run.fixture_row(1).initiative = Some(12);
            run.fixture_state().order = vec![0, 2, 1];
            run.fixture_row(2).initiative = Some(12);
            run.play(Command::Initiative(2, Some(12)));
            assert_eq!(run.state().order, order, "roster ties: {roster_ties}");
            assert_eq!(run.current(), Some(0));
        }
    }

    #[test]
    fn the_current_row_keeps_its_turn_and_moves_when_it_ends() {
        // Up: it has acted, and the row it passed has too, so the next turn is the one after.
        let mut run = started();
        run.play(Command::Next);
        run.play(Command::Next);
        run.play(Command::Initiative(2, Some(18)));
        assert_eq!(turns(&run), (vec![0, 1, 2], Some(2)));
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("when this turn ends"), "{notice}");
        assert!(notice.contains("acts next round"), "{notice}");
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![0, 2, 1], Some(0)));
        assert_eq!(run.state().round, 2);
        // Down, as a delay: the next row acts, and then this one.
        let mut run = self::run();
        begin(&mut run);
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(turns(&run), (vec![0, 1, 2], Some(0)));
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("acts later this round"), "{notice}");
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![1, 0, 2], Some(1)));
        run.play(Command::Next);
        assert_eq!((run.current(), run.state().round), (Some(0), 1));
        // To the top from the last place: it opens the next round.
        let mut run = self::run();
        begin(&mut run);
        run.play(Command::Next);
        run.play(Command::Next);
        run.play(Command::Initiative(2, Some(25)));
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![2, 0, 1], Some(2)));
        assert_eq!(run.state().round, 2);
        // A total that keeps its place keeps the turn, and says so.
        let mut run = self::run();
        begin(&mut run);
        run.play(Command::Initiative(0, Some(17)));
        assert!(run.notice.as_deref().unwrap().contains("The turn stays"));
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![0, 1, 2], Some(1)));
    }

    /// Whose turn each Next gives, as (round, participant).
    fn next_turns(run: &mut Run, count: usize) -> Vec<(u64, usize)> {
        (0..count)
            .map(|_| {
                run.play(Command::Next);
                (run.state().round, run.current().unwrap())
            })
            .collect()
    }

    #[test]
    fn a_change_with_nobody_present_ends_and_says_so() {
        let mut run = started();
        for index in 0..3 {
            run.play(Command::Presence(index, false));
        }
        run.play(Command::Initiative(0, Some(1)));
        assert!(
            run.notice
                .as_deref()
                .unwrap()
                .contains("when this turn ends")
        );
        assert_eq!(run.current(), None);
        assert_eq!(run.strip().next, None);
        assert_eq!(run.apply(Command::Next), Err(NOBODY_PRESENT.into()));
        let at = run.state().order[run.state().cursor];
        run.play(Command::Presence(at, true));
        assert_eq!(run.current(), Some(at));
    }

    #[test]
    fn a_tie_out_of_roster_order_is_no_change_to_wait_for() {
        // An arrival moved within a tie, or a tie set by hand before the campaign chose
        // roster order. Each row still acts once a round.
        let mut run = started();
        run.fixture_row(2).initiative = Some(15);
        run.fixture_state().order = vec![0, 2, 1];
        run.initiative.roster_ties = true;
        assert_eq!(
            next_turns(&mut run, 5),
            vec![(1, 2), (1, 1), (2, 0), (2, 2), (2, 1)]
        );
    }

    #[test]
    fn a_delay_past_an_absent_row_acts_later_this_round() {
        let mut run = started();
        run.play(Command::Presence(1, false));
        // 12 is above the 10 whose turn is next, so this row acts before it.
        run.play(Command::Initiative(0, Some(12)));
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("acts later this round"), "{notice}");
        assert_eq!(next_turns(&mut run, 3), vec![(1, 0), (1, 2), (2, 0)]);
        assert_eq!(run.state().order, vec![1, 0, 2]);
    }

    #[test]
    fn a_row_placed_while_the_current_row_waits_goes_beside_the_others() {
        let mut run = started();
        run.play(Command::Next);
        // The current row waits at 1, where 15 was.
        run.play(Command::Initiative(1, Some(1)));
        // 5 goes after 10, not before the 1 that waits.
        run.play(Command::Initiative(0, Some(5)));
        assert_eq!(turns(&run), (vec![1, 2, 0], Some(1)));
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![2, 0, 1], Some(2)));
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![2, 0, 1], Some(0)));
        run.play(Command::Next);
        assert_eq!((run.current(), run.state().round), (Some(1), 1));
    }

    /// An arrival's words never break after `·` or after `at` before its number: both are
    /// followed by a no-break space, so no line of the message ends with them.
    fn assert_arrival_wraps(message: &str) {
        assert!(!message.contains("· "), "{message}");
        assert!(
            !(0..10).any(|digit| message.contains(&format!(" at {digit}"))),
            "{message}"
        );
    }

    #[test]
    fn saved_row_keeps_the_close_dialog_change_label() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        run.play(Command::Damage(0, 3));
        let expected =
            Run::change_with_result(run.state(), run.last_step().unwrap(), run.undo_target());
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        let info = reopened.info(PathBuf::new(), None, true);
        assert!(
            info.label.contains(&format!(" · Last: {expected}")),
            "{}",
            info.label
        );
        assert!(expected.contains("HP left"));
    }

    #[test]
    fn panel_choice_does_not_claim_the_sheet_changed() {
        let mut run = run();
        let line = format!("{}: HP 20 → 18", run.row(0).name);
        run.note_sync_changes(&[], std::slice::from_ref(&line));
        assert!(run.notice.is_none());
        assert!(run.notice_summary.is_none());
        assert!(run.last_log().contains(&line));
    }

    #[test]
    fn a_wrong_initiative_moves_its_row_and_the_turn_stays_with_one_step_back() {
        let mut run = started();
        let current = run.current().unwrap();
        let other = (0..run.participant_count())
            .find(|index| *index != current)
            .unwrap();
        let order = run.state().order.clone();
        run.play(Command::Initiative(other, Some(100)));
        assert_eq!(run.state().order[0], other);
        assert_eq!(run.current(), Some(current));
        run.undo();
        assert_eq!(run.state().order, order);
        assert!(run.apply(Command::Initiative(other, None)).is_err());
    }
    #[test]
    fn only_the_dm_moves_a_run_on_the_timeline() {
        let mut run = started();
        let fact = run.timeline_fact();
        // A sheet's change reaches the log with no step of the DM's.
        run.fixture_state()
            .log
            .push("Kestrel: HP changed on D&D Beyond.".into());
        assert_eq!(run.timeline_fact(), fact);
        run.play(Command::Damage(0, 1));
        let hit = run.timeline_fact();
        assert!(hit.played_since(&fact));
        run.undo();
        assert!(run.timeline_fact().played_since(&hit));
    }

    #[test]
    fn a_setup_with_nothing_done_is_untouched_until_sync_changes_it() {
        let mut run = run();
        assert!(run.untouched_setup(false));
        run.ad_hoc.hp = "12x".into();
        assert!(
            !run.untouched_setup(false),
            "an unsubmitted arrival needs this file"
        );
        run.ad_hoc.hp.clear();
        assert!(run.untouched_setup(false));
        *run.fixture_undo_stopped() = true;
        assert!(!run.untouched_setup(false));
    }
    #[test]
    fn a_ctrl_click_on_the_selected_row_gives_the_selection_to_another_target() {
        let mut run = run();
        run.toggle_target(1);
        assert!(run.page.also.contains(&1));
        run.toggle_target(0);
        assert_eq!(run.page.selected, 1);
        assert!(run.page.also.is_empty());
    }
    #[test]
    fn the_prep_tab_separates_a_runs_words_from_its_setup() {
        let mut run = run();
        run.setup_details = format!("Ash falls.\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```");
        let (prep, technical) = run.prep();
        assert_eq!(prep, "Ash falls.");
        assert!(technical.unwrap().contains("roster"));
        // A run with no setup has only words.
        run.setup_details = "Only words.".into();
        assert_eq!(run.prep(), ("Only words.", None));
        // iter-24-B AB1, FB1: Save encounter gives the run from that encounter its new words.
        // The setup and the combat state (damage, a condition, the round) stay; another
        // encounter's save changes nothing.
        run.setup_details = format!("Ash falls.\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```");
        let encounter = Uuid::new_v4();
        run.source = encounter;
        begin(&mut run);
        run.play(Command::Damage(0, 3));
        run.play(Command::Condition(0, "Prone".into()));
        let state = (
            run.row(0).hp(),
            run.row(0).conditions.clone(),
            run.state().round,
            run.state().phase.clone(),
        );
        assert!(state.0.is_some() && state.1.contains(&Condition::from("Prone")));
        run.save_step(SaveMove::Clean);
        assert!(!run.follow_prep(Uuid::new_v4(), "Other words."));
        assert_eq!(run.prep().0, "Ash falls.");
        assert!(!run.saving().pending());
        assert!(run.follow_prep(encounter, "The bridge groans.\n"));
        let (prep, technical) = run.prep();
        assert_eq!(prep, "The bridge groans.");
        assert!(technical.unwrap().contains("roster: []"));
        assert!(
            run.saving().pending(),
            "the run file is written with the new words"
        );
        assert_eq!(
            (
                run.row(0).hp(),
                run.row(0).conditions.clone(),
                run.state().round,
                run.state().phase.clone(),
            ),
            state
        );
        // The same words again change nothing.
        assert!(!run.follow_prep(encounter, "The bridge groans."));
    }
    #[test]
    fn a_later_rest_restores_saved_setup_once_with_undo_but_keeps_combat_hp() {
        let folder = tempfile::tempdir().unwrap();
        let mut setup = run();
        linked(&mut setup, 0, "42");
        setup.fixture_row(0).set_hp(Some(3));
        setup.fixture_row(0).temporary_hp = 2;
        let campaign = stored(&mut setup, folder.path());
        let mut resumed = close_and_reopen(&mut setup, campaign);
        resumed.rest_saved_setup(1);
        assert_eq!(resumed.row(0).hp(), resumed.row(0).max_hp);
        assert_eq!(resumed.row(0).temporary_hp, 0);
        // FM1: Splat made the fill, so it is no Undo step. `Use the saved HP` is the way back.
        assert_eq!(resumed.step_count(), 0);
        assert_eq!(resumed.undo_label(), "Undo");
        assert_eq!(resumed.saved_hp(), SavedHp::Offered);
        assert_eq!(resumed.last_log(), "Party HP is full after the long rest.");
        resumed.use_saved_hp().unwrap();
        assert_eq!(
            (resumed.row(0).hp(), resumed.row(0).temporary_hp),
            (Some(3), 2)
        );
        // The rest's order is saved, so a reopened run does not take the same rest again.
        let mut again = close_and_reopen(&mut resumed, campaign);
        again.rest_saved_setup(1);
        assert_eq!(again.row(0).hp(), Some(3));
        let mut reopened = resumed;
        reopened.rest_saved_setup(1);
        assert_eq!(reopened.row(0).hp(), Some(3));
        reopened.rest_saved_setup(2);
        assert_eq!(reopened.step_count(), 1, "only Use the saved HP is a step");
        // The rest came after that step, so its kept state has the rest's full HP too: Undo
        // of the older step does not take the rest away with it.
        assert_eq!(
            reopened.steps[0].state.participants[0].hp(),
            reopened.row(0).max_hp
        );
        // Astra 1: the newest Undo step is still the first rest's `Use the saved HP`, but this
        // rest has an offer of its own: it shows, it puts back this Setup's saved HP, and its
        // Undo gives back the full HP.
        assert_eq!(
            reopened.saved_hp(),
            SavedHp::Offered,
            "the second rest offers its saved HP"
        );
        reopened.use_saved_hp().unwrap();
        let first = |run: &Run| (run.row(0).hp(), run.row(0).temporary_hp);
        assert_eq!(first(&reopened), (Some(3), 2));
        assert_eq!(reopened.saved_hp(), SavedHp::Used);
        reopened.undo();
        assert_eq!(first(&reopened), (reopened.row(0).max_hp, 0));
        assert_eq!(reopened.saved_hp(), SavedHp::Offered);
        begin(&mut reopened);
        reopened.fixture_row(0).set_hp(Some(4));
        let mut combat = reopened;
        let steps = combat.step_count();
        assert_eq!(
            steps, 5,
            "Use the saved HP, and the four steps that began the fight"
        );
        combat.rest_saved_setup(3);
        assert_eq!(combat.row(0).hp(), Some(4));
        assert_eq!(combat.step_count(), steps, "a rest is no step in combat");
        let mut setup = run();
        linked(&mut setup, 0, "42");
        setup.fixture_row(0).set_hp(Some(3));
        setup.remember_rest(3);
        setup.rest_saved_setup(3);
        assert_eq!(setup.row(0).hp(), Some(3));
        // A hero at 0 HP with death saves: the rest's full HP clears them in the run and in
        // each kept state, so Undo of an older step does not bring them back.
        let mut down = run();
        linked(&mut down, 0, "42");
        down.fixture_row(0).set_hp(Some(0));
        down.fixture_row(0).successes = 1;
        down.fixture_row(0).failures = 2;
        down.play(Command::Initiative(1, Some(10)));
        down.rest_saved_setup(1);
        let saves = |p: &Participant| (p.hp(), p.successes, p.failures);
        let full = (down.row(0).max_hp, 0, 0);
        assert_eq!(saves(down.row(0)), full);
        down.undo();
        assert_eq!(saves(down.row(0)), full, "Undo keeps the rest");
    }
    #[test]
    fn use_the_saved_hp_is_its_own_step_and_undo_gives_back_the_full_hp() {
        let folder = tempfile::tempdir().unwrap();
        let mut setup = run();
        linked(&mut setup, 0, "42");
        linked(&mut setup, 1, "43");
        setup.fixture_row(0).set_hp(Some(3));
        setup.fixture_row(0).temporary_hp = 2;
        setup.fixture_row(1).set_hp(Some(5));
        setup.fixture_row(1).temporary_hp = 0;
        // Slot 2 is not a hero: the rest does not touch it, and neither does the saved HP.
        setup.fixture_row(2).set_hp(Some(1));
        let campaign = stored(&mut setup, folder.path());
        let mut run = close_and_reopen(&mut setup, campaign);
        let max = run.row(0).max_hp;
        let hp = |run: &Run| {
            run.state()
                .participants
                .iter()
                .map(|p| (p.hp(), p.temporary_hp))
                .collect::<Vec<_>>()
        };
        let other = hp(&run)[2];
        let saved = vec![(Some(3), 2), (Some(5), 0), other];
        let full = vec![(max, 0), (max, 0), other];
        run.rest_saved_setup(1);
        assert_eq!(hp(&run), full);
        assert_eq!(run.saved_hp(), SavedHp::Offered);

        let before = run.log_len();
        run.use_saved_hp().unwrap();
        assert_eq!(
            hp(&run),
            saved,
            "Use the saved HP puts back every hero's HP"
        );
        assert_eq!(
            run.state()
                .log
                .iter()
                .filter(|line| *line == SAVED_HP_USED)
                .count(),
            1,
            "The Log names the step once"
        );
        assert_eq!(
            run.state().log[before],
            SAVED_HP_USED,
            "before each hero's line"
        );
        // A named step, so the rest's full HP is still one Undo away. The fill is no step.
        assert_eq!(run.step_count(), 1);
        // FH4: one name for the step, in the header and in the message's Undo.
        assert_eq!(run.undo_label(), "Undo: use saved HP");
        assert_eq!(run.saved_hp(), SavedHp::Used);
        assert!(run.back_to_sheets().is_none());
        assert!(run.use_saved_hp().is_err(), "the press cannot repeat");

        // Review of PR 338 (P1): A's footer Undo is pressed in the frame in which the body adds
        // step B. The stack's Undo would take back B, so the press is refused: B's change
        // stays, A's HP stays, and A's line stays in its store.
        let a_step = run.newest_step_id().unwrap();
        let b_max = run.row(2).max_hp;
        // The footer's line as the page shows it, its press made before B (as a press that
        // the page drew before the step lands).
        let frame = crate::design::outcome::PaneFrame::new();
        let press = run
            .run_messages(&frame, true)
            .into_plain()
            .iter()
            .find(|line| {
                line.undo
                    .as_ref()
                    .is_some_and(|undo| undo.label == "Undo: use saved HP")
            })
            .and_then(crate::design::outcome::plain::PlainLine::press_undo)
            .expect("the footer offers Undo: use saved HP");
        run.play(Command::Health(2, Some(2), b_max));
        run.run_press(Some(press), &mut None);
        assert_eq!(run.row(2).hp(), Some(2), "iter-28-R-P1: B's change stays");
        assert_eq!(hp(&run)[..2], saved[..2], "iter-28-R-P1: A's HP stays");
        assert!(
            run.step_results()
                .get(&StepOwner {
                    run: run.results_scope(),
                    step: a_step,
                })
                .is_some(),
            "iter-28-R-P1: A's line stays"
        );
        run.undo();

        run.undo();
        assert_eq!(hp(&run), full, "Undo gives back the full HP");
        assert!(!run.state().log.iter().any(|line| line == SAVED_HP_USED));
        assert_eq!(run.undo_label(), "Undo", "the fill itself is no step");
        assert_eq!(run.saved_hp(), SavedHp::Offered, "and its offer is back");
        // FM1: no Undo takes the fill away; Use the saved HP is the one way back.
        run.undo();
        assert_eq!(hp(&run), full, "Undo has no step of the fill to take back");
        assert_eq!(run.saved_hp(), SavedHp::Offered);
        // Any other change to a hero's HP ends the offer, as the newest change used to.
        run.play(Command::Health(0, Some(1), max));
        assert_eq!(run.saved_hp(), SavedHp::None);
        assert!(run.use_saved_hp().is_err());
        assert!(run.back_to_sheets().is_none());
        run.undo();
        assert_eq!(
            run.saved_hp(),
            SavedHp::Offered,
            "Undo of that change brings the offer back"
        );

        // The result lasts until the next step.
        let mut again = close_and_reopen(&mut run, campaign);
        again.rest_saved_setup(2);
        again.use_saved_hp().unwrap();
        again
            .apply(Command::Initiative(0, Some(12)))
            .expect("a later step");
        assert_ne!(
            again.saved_hp(),
            SavedHp::Used,
            "the result lasts until the next step"
        );

        // With no hero, the rest has nothing to put back and offers nothing.
        let mut monsters = run_with_rest_and_no_hero(folder.path());
        assert_eq!(monsters.saved_hp(), SavedHp::None);
        assert!(monsters.use_saved_hp().is_err());
    }
    fn run_with_rest_and_no_hero(dir: &std::path::Path) -> Run {
        let mut setup = run();
        let campaign = stored(&mut setup, dir);
        let mut run = close_and_reopen(&mut setup, campaign);
        run.rest_saved_setup(1);
        run
    }

    #[test]
    fn a_player_starts_from_the_last_fight_and_the_sheet_is_one_step_back() {
        let id = Uuid::new_v4();
        let entry = Entry::parse(
            "Hero.md",
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: Hero\nsplat_creature: {{size: medium}}\nsplat_external: {{provider: test}}\nsplat_stats:\n  max_hp: {{value: 41}}\n  initiative: {{value: 3}}\nsplat_initial:\n  hp: 11\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let mut hero =
            Participant::new("hero".into(), "party".into(), entry, &Mapping::new(), true).unwrap();
        let carry = Carry {
            rest_order: 0,
            from: "the bridge".into(),
            full: false,
            values: BTreeMap::from([(id, (7, 2))]),
            missing: Vec::new(),
        };
        assert_eq!(hero.carry_over(&carry), Some((Some(11), 0)));
        assert_eq!((hero.hp(), hero.temporary_hp), (Some(7), 2));
        // A value the same as the sheet has nothing to say.
        assert_eq!(hero.carry_over(&carry), None);
        let rested = Carry {
            rest_order: 1,
            from: "the long rest".into(),
            full: true,
            values: BTreeMap::new(),
            missing: vec!["the shrine".into()],
        };
        hero.carry_over(&rested);
        assert_eq!((hero.hp(), hero.temporary_hp), (Some(41), 0));
        // A ruling is not what the sheet began with, so sync treats it as the DM's value.
        assert_eq!(hero.started.hp, Some(7));

        // After each session switch the automatic values are still eligible for the next.
        let mut setup = Run::new(
            Uuid::new_v4(),
            "Setup".into(),
            vec![hero.clone()],
            String::new(),
        )
        .unwrap();
        setup.starting_hp(vec![0], Some(&carry));
        setup.switch_setup_session(Some(&rested));
        assert_eq!(
            setup.row(0).hp(),
            Some(41),
            "the rested session restores automatic HP"
        );
        setup.switch_setup_session(Some(&carry));
        assert_eq!(setup.row(0).hp(), Some(7), "back to the first session");

        let mut run = Run::new(
            Uuid::new_v4(),
            "Next".into(),
            vec![hero.clone()],
            String::new(),
        )
        .unwrap();
        run.note_carry(&rested, vec![(0, Some(11), 0)]);
        assert!(run.carry_missing().unwrap().contains("the shrine"));
        // iter-23-S FL3: full HP from a rest is not carried over, and `Last:` uses the rest's
        // own lower-case step words.
        assert_eq!(run.state().log.last().map(String::as_str), Some(REST_LOG));
        assert_eq!(run.state().last_change.as_deref(), Some(REST_STEP));
        let mut after_fight =
            Run::new(Uuid::new_v4(), "Later".into(), vec![hero], String::new()).unwrap();
        after_fight.note_carry(&carry, vec![(0, Some(11), 0)]);
        assert_eq!(
            after_fight.state().last_change.as_deref(),
            Some("party HP carried over from the bridge")
        );
        assert!(after_fight.last_log().contains("carried over"));
        let (from, back) = run.back_to_sheets().unwrap();
        assert_eq!(from, "the long rest");
        run.apply(back).unwrap();
        assert_eq!(run.row(0).hp(), Some(11));
        assert_eq!(run.undo_label(), "Undo: HP from the sheets");
        assert!(run.back_to_sheets().is_none());
        run.undo();
        assert_eq!(run.row(0).hp(), Some(41));

        // The hero joins a fight they were not in, late, from Arrivals: with the HP the session
        // carries, on the typed total, as one step that Undo takes back. A hero who is here is
        // not offered again, and one marked absent arrives by the same press.
        let definition = run.row(0).definition.clone();
        let mut late = super::tests::run();
        // A creature on the party's side holds a total that a late player never takes.
        late.fixture_row(1).side = "party".into();
        for at in 0..3 {
            late.play(Command::Initiative(at, Some(10)));
        }
        late.play(Command::Begin);
        late.play(Command::Next);
        let goblin = late.row(0).hp();
        late.play(Command::Damage(0, 2));
        late.party = Some(Arc::new(vec![Arc::new(RunCreature {
            npc_stat: None,
            entry: definition,
            source: None,
            lower: "hero".into(),
            detail: String::new(),
            hp_missing: false,
        })]));
        let offered = |run: &Run| -> Vec<Option<usize>> {
            run.members_to_join()
                .iter()
                .map(|join| join.absent)
                .collect()
        };
        let footer = |run: &mut Run| -> Vec<String> {
            let frame = crate::design::outcome::PaneFrame::new();
            let mut messages = crate::design::outcome::Messages::new();
            run.arrival_lines(&mut messages, &frame);
            messages
                .into_plain()
                .into_iter()
                .flat_map(|line| line.choices.into_iter().map(|choice| choice.words))
                .collect()
        };
        assert_eq!(offered(&late), [None], "the hero is not in the fight");
        late.member_totals.insert(id, "10".into());
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut late, dir.path());
        let path = late.path().unwrap().to_owned();
        let before = fs::read(&path).unwrap();
        fs::write(&path, b"outside").unwrap();
        late.member_joins(id, Some(&carry));
        let kept = late.has_disk_conflict()
            && late.state().participants.len() == 3
            && late.member_totals.get(&id).is_some_and(|text| text == "10");
        fs::write(&path, before).unwrap();
        late.member_joins(id, Some(&carry));
        let reopened = Run::open(&path, campaign).unwrap();
        assert!(
            kept && reopened.state().participants.get(3).is_some_and(|p| (
                p.hp(),
                p.temporary_hp,
                p.initiative
            ) == (
                Some(7),
                2,
                Some(10)
            )),
            "late member keeps the total then writes carried HP before poll"
        );
        assert!(
            !late.member_totals.contains_key(&id),
            "the member total is spent"
        );
        assert_eq!(late.error, None);
        let hero = late.state().participants.last().unwrap();
        assert_eq!(
            (
                hero.name.as_str(),
                hero.hp(),
                hero.temporary_hp,
                hero.initiative,
                hero.present,
                hero.npc
            ),
            ("Hero", Some(7), 2, Some(10), true, false),
            "the hero joins with the carried HP, on the typed total"
        );
        assert_eq!(late.undo_label(), "Undo: add Hero");
        // A tie: the footer offers Move, as for any arrival. The move and its Undo keep the turn.
        let choices = footer(&mut late);
        assert!(
            choices.iter().any(|words| words.starts_with("Move Hero")),
            "a tied late member offers Move: {choices:?}"
        );
        let turn = late.current();
        let place = |run: &Run, row: usize| run.state().order.iter().position(|i| *i == row);
        late.play(Command::MoveArrivalBefore(3, 2));
        assert!(
            place(&late, 3) < place(&late, 2),
            "Move puts the hero first"
        );
        assert_eq!(late.current(), turn, "the move keeps the turn");
        late.undo();
        assert!(place(&late, 3) > place(&late, 2));
        assert_eq!(late.current(), turn, "and so does its Undo");
        // The hero's sheet arrives with other HP: only the steps that hold the hero take it,
        // and the step from before the hero was here stays.
        late.fixture_row(3).set_hp(Some(30));
        late.note_sheet_update(&["Hero: HP 30".to_owned()]);
        assert!(
            step_labels(&late)
                .iter()
                .any(|label| label.contains("damage")),
            "the late sheet keeps an older step: {:?}",
            step_labels(&late)
        );
        assert!(
            offered(&late).is_empty(),
            "a hero who is here is not offered"
        );
        late.member_joins(id, Some(&carry));
        assert_eq!(late.state().participants.len(), 4, "nor joins twice");
        late.play(Command::Presence(3, false));
        assert_eq!(offered(&late), [Some(3)], "absent, at their row");
        late.member_joins(id, None);
        assert!(late.row(3).present, "and arrives");
        for _ in 0..3 {
            late.undo();
        }
        assert_eq!(
            late.state().participants.len(),
            3,
            "Undo takes the join back"
        );
        assert_eq!(offered(&late), [None]);
        late.undo();
        assert_eq!(
            late.row(0).hp(),
            goblin,
            "then Undo gives the goblin's HP back"
        );
        // A blank total, with initiative by side: the player rolls their own, never the
        // party side's total.
        late.initiative.grouping = Grouping::BySide;
        late.member_joins(id, None);
        assert_eq!(late.error, None);
        let hero = late.state().participants.last().unwrap();
        let line = late.last_log();
        assert_eq!(
            (hero.shared_roll.as_deref(), line.contains("Hero: ")),
            (None, true),
            "a blank total rolls the hero's own initiative: {line}"
        );
    }
    #[test]
    fn a_monster_does_not_carry_anything() {
        let id = Uuid::new_v4();
        let entry = Entry::parse(
            "Wolf.md",
            &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: Wolf\nsplat_creature: {{size: medium}}\nsplat_stats:\n  max_hp: {{value: 11}}\n"), "").expect("schema-2 fixture"),
        )
        .unwrap();
        let mut wolf = Participant::new(
            "wolf".into(),
            "enemies".into(),
            entry,
            &Mapping::new(),
            true,
        )
        .unwrap();
        let carry = Carry {
            rest_order: 0,
            from: "the bridge".into(),
            full: true,
            values: BTreeMap::from([(id, (1, 0))]),
            missing: Vec::new(),
        };
        assert_eq!(wolf.carry_over(&carry), None);
        assert_eq!(wolf.hp(), Some(11));
    }
    #[test]
    fn initiative_digits_merge_into_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_path_buf();
        // Bytes that Splat would not write itself, as a sync tool can leave them.
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let before = serde_json::to_vec(&value).unwrap();
        fs::write(&path, &before).unwrap();
        let mut run = Run::open(&path, campaign).unwrap();
        run.play(Command::Initiative(0, Some(1)));
        // An autosave between the digits: the merged step keeps the bytes from before its
        // first digit (#1089).
        run.save().unwrap();
        run.play(Command::Initiative(0, Some(15)));
        assert_eq!(run.step_count(), 1);
        assert_eq!(run.row(0).initiative, Some(15));
        run.save().unwrap();
        run.undo();
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "Undo gives back the file from before the first digit"
        );
        run.redo();
        assert_eq!(run.row(0).initiative, Some(15));
        run.play(Command::Initiative(1, Some(3)));
        assert_eq!(run.step_count(), 2);
        run.undo();
        run.redo();
        run.play(Command::Initiative(1, Some(30)));
        assert_eq!(
            run.step_count(),
            3,
            "travel ends the edit before the next total"
        );
    }
    #[test]
    fn a_sheet_update_keeps_unrelated_steps_and_never_restores_old_sheet_values() {
        let (mut run, name, max) = matched_with_sheet(5);
        let earlier = run.step_count();
        let unrelated_hp = run.row(1).hp();
        let unrelated_temp = run.row(1).temporary_hp;
        run.play(Command::Damage(1, 5));
        run.play(Command::Damage(0, 1));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 6); // Acknowledge the local damage first.
        read_sheet(&mut run, max, 8);
        assert_eq!(
            run.step_count(),
            earlier + 1,
            "the unrelated step stays and the character's own step is removed: {:?}; HP {:?}; conflicts {:?}",
            step_labels(&run),
            run.row(0).hp(),
            run.syncs()[&0].conflict_keys()
        );
        // FJ1: the notice says the update took Undo steps away, not only the Log.
        let summary = run.notice_summary.clone().unwrap_or_default();
        assert!(
            summary.starts_with(&name)
                && summary.contains(" · ")
                && summary.contains(" Undo step")
                && summary.ends_with(" removed"),
            "the notice counts the removed steps: {summary}"
        );
        assert_eq!(run.removed_steps, 0, "the notice took the count");
        run.undo();
        assert_eq!(run.row(1).hp(), unrelated_hp);
        assert_eq!(run.row(1).temporary_hp, unrelated_temp);
        assert_eq!(run.row(0).hp(), Some(max - 8));
        assert!(
            run.state()
                .log
                .iter()
                .any(|line| line.contains("removed Undo steps"))
        );
        // Must stay true: a later notice that removed nothing says nothing of Undo.
        run.note_sync_changes(&[format!("{name}: HP 1 → 2")], &[]);
        let later = run.notice_summary.clone().unwrap_or_default();
        assert!(
            later.starts_with(&name) && !later.contains("removed"),
            "{later}"
        );
    }
    #[test]
    fn a_sheet_update_drops_an_atomic_step_and_logs_its_unsafe_earlier_steps() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.play(Command::Damage(1, 5));
        run.play(Command::Several(vec![
            Command::Damage(0, 1),
            Command::Damage(1, 2),
        ]));
        run.play(Command::Note(2, "Still here".into()));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 6);
        read_sheet(&mut run, max, 8);
        assert!(
            step_labels(&run)
                .iter()
                .all(|label| !label.contains("damage"))
        );
        assert!(run.undo_label().contains("note"));
        let hp = run.row(1).hp();
        run.undo();
        assert_eq!(run.row(0).hp(), Some(max - 8));
        assert_eq!(run.row(1).hp(), hp);
        assert!(!run.row(2).notes.contains("Still here"));
        assert!(
            run.state()
                .log
                .iter()
                .any(|line| line.contains("removed Undo steps") && line.contains("damage"))
        );
    }
    #[test]
    fn calendar_dates_use_the_timestamp() {
        assert_eq!(calendar_date(0), "1970-01-01");
        assert_eq!(calendar_date(1_767_236_400), "2026-01-01");
    }
    #[test]
    fn failed_npc_roll_is_atomic_and_surprise_uses_disadvantage() {
        let mut run = run();
        run.fixture_state().random = Random::controlled([18, 4, 10, 12]);
        run.fixture_row(0).initiative_mode = -1;
        run.fixture_row(2).initiative_bonus = None;
        assert!(run.apply(Command::RollNpcs(Grouping::Individual)).is_err());
        run.focus_row(2, RowFocus::SetupTotal);
        run.setup_inputs.insert(2, "-".into());
        run.roll_npcs(Grouping::Individual);
        let typed = run.setup_inputs.get(&2).map(String::as_str);
        assert_eq!(
            (
                typed,
                run.page.wants_row(&run.row(2).key, RowFocus::SetupTotal)
            ),
            (Some("-"), true),
            "refused roll keeps initiative and focus"
        );
        assert!(
            run.state()
                .participants
                .iter()
                .all(|p| p.initiative.is_none())
        );
        run.fixture_row(2).initiative_bonus = Some(2);
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.row(0).initiative, Some(6));
    }
    // ---- Notes beside a run ------------------------------------------------------------
    #[test]
    fn a_table_roll_keeps_its_row_in_the_log_and_undo_takes_it_back() {
        let mut run = run();
        let table = |typed| crate::roll_table::TableRoll {
            key: "gifts".into(),
            dice: "1d6".into(),
            typed,
            rows: vec![crate::roll_table::RollRow {
                min: 1,
                max: 6,
                text: "A potion".into(),
            }],
        };
        let before = run.log_len();
        let result = run.roll_table(table(None)).unwrap();
        let line = result.line();
        assert!(
            line.starts_with("Rolled ") && line.contains(" on 1d6:") && line.ends_with("A potion"),
            "{line}"
        );
        assert_eq!(run.log_len(), before + 1);
        run.undo();
        assert_eq!(run.log_len(), before);
        // A player's own dice take no draw from the run's stream.
        assert_eq!(
            run.roll_table(table(Some(3))).unwrap().line(),
            "Typed 3 on 1d6: A potion"
        );
    }

    /// What the app does with the open run after each step: it tells the Timeline what
    /// changed, and both save. A run that closed has its last result saved at once.
    fn tell(
        book: &mut crate::timeline::Book,
        said: &mut Option<crate::timeline::RunFact>,
        mut run: Option<&mut Run>,
        session: Option<Uuid>,
    ) {
        let fact = run.as_deref().map(Run::timeline_fact);
        if fact != *said {
            match &fact {
                Some(fact) => book.record_change(said.as_ref(), fact, session, None),
                None => book.save(),
            }
            *said = fact;
        }
        if let Some(run) = run.as_mut() {
            run.save_step(SaveMove::Edit);
            run.save().unwrap();
        }
        if book.unreadable().is_none() {
            book.save();
        }
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Walk {
        Plain,
        /// `Timeline.md` cannot be read while the fight goes on, and is repaired at the end.
        Outage,
        /// The party is kept synced, and a sheet changes after the ending.
        Synced,
    }
    /// Fight A, then fight B, which ends by mistake. After a close and a restart B goes on from
    /// its file, a round is played, B ends again, and Undo goes back through all of it. B is
    /// the fight played last at every step, so the next fight takes B's HP, and the Timeline,
    /// the plan row and the Encounters lists say how B stands.
    fn the_fight_played_last_goes_on(walk: Walk) {
        use crate::timeline::{Book, FILE, FightStatus, party_state};
        const HERO: Uuid = Uuid::from_u128(42);
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Runs");
        fs::create_dir(&dir).unwrap();
        let campaign = Uuid::new_v4();
        let played = Uuid::new_v4();
        let session = Some(played);
        let hurt = |run: &mut Run, damage: i64| {
            if walk == Walk::Synced {
                // The sheet has the damage, and the run takes it from there.
                let max = run.row(0).max_hp.unwrap();
                first_sync(run, max, damage);
            } else {
                run.play(Command::Damage(0, damage));
            }
        };
        let fight = |book: &mut Book, name: &str, damage: i64| {
            let mut run = run();
            run.name = name.into();
            linked(&mut run, 0, "11");
            let mut hero = (*run.row(0).definition).clone();
            hero.id = HERO;
            run.fixture_row(0).definition = Arc::new(hero);
            if walk == Walk::Synced {
                run.keep_party_synced();
            }
            begin(&mut run);
            run.configure_storage(campaign, &dir, Initiative::default())
                .unwrap();
            let mut said = None;
            tell(book, &mut said, Some(&mut run), session);
            hurt(&mut run, damage);
            run.play(Command::Next);
            tell(book, &mut said, Some(&mut run), session);
            run.play(Command::End("Won".into()));
            tell(book, &mut said, Some(&mut run), session);
            tell(book, &mut said, None, session);
            run
        };
        let mut book = Book::default();
        book.open(Some(temp.path()));
        let a = fight(&mut book, "A", 5);
        let b = fight(&mut book, "B", 9);

        // The app starts again.
        let mut book = Book::default();
        book.open(Some(temp.path()));
        let event = |book: &Book, run: Uuid| {
            book.events()
                .iter()
                .find(|event| event.run == Some(run))
                .cloned()
                .unwrap()
        };
        // The fight the next one starts from, and the hero's HP there, read as the app reads it.
        let carried = |book: &Book| {
            let mut found = None;
            for (id, _) in party_state(book.events(), session).fights {
                let path = find_run(&dir, campaign, id).unwrap();
                if let Some(&(hp, _)) = party_at_end(&path, campaign).unwrap().get(&HERO) {
                    found = Some((id, hp));
                }
            }
            found.unwrap()
        };
        let place = event(&book, b.id).played_order;
        let standing = |run: &Run| run.info(PathBuf::new(), None, true).standing;
        // Issue #507: a refused act's typed answer, its words and its tone, never a run error.
        let answer = |run: &Run| {
            assert!(
                run.error.is_none(),
                "a refusal is no run error: {:?}",
                run.error
            );
            run.unend_refused
                .as_ref()
                .map(|(_, _, refusal)| (refusal.words().as_str().to_owned(), refusal.tone()))
        };
        let later = |act: &str| {
            Some((
                format!(
                    "{act} A later fight or rest was played. Start another fight to play it again."
                ),
                crate::design::Tone::Warning,
            ))
        };
        // B is the last fight, with this result, and the next fight starts from its HP.
        let b_is_last = |book: &Book, b: &Run, result: &str, plan: &str, open: bool| {
            let said = event(book, b.id);
            assert_eq!(said.result, result);
            let fact = b.timeline_fact();
            let row = b.info(PathBuf::new(), None, true);
            let status = if open {
                FightStatus::Live(&fact)
            } else {
                FightStatus::Saved(&row)
            };
            assert_eq!(status.summary(false), plan);
            assert_eq!(said.played_order, place, "B keeps its place");
            assert_eq!(
                carried(book),
                (b.id, b.row(0).hp().unwrap()),
                "after {result}"
            );
            assert_eq!(continue_blocked(book.events(), true, b.id), None);
        };
        b_is_last(&book, &b, "Won, round 1", "Won · Round 1", false);

        // Continue fight is for the fight that was played last. A was not, so A says why.
        assert_eq!(
            continue_blocked(book.events(), true, a.id),
            Some(CONTINUE_LATER)
        );
        assert_eq!(
            continue_blocked(book.events(), false, b.id),
            Some(CONTINUE_NEEDS_TIMELINE)
        );
        assert_eq!(
            continue_blocked(book.events(), true, Uuid::new_v4()),
            Some(CONTINUE_NO_EVENT)
        );
        // FI1: a deleted encounter cannot start a new run, so its reason keeps only the cause.
        // While the encounter exists, and for a reason that names no new run, the words stay.
        for (reason, gone) in [
            (
                CONTINUE_LATER,
                "This fight cannot go on: a later fight or rest was played.",
            ),
            (
                CONTINUE_NO_EVENT,
                "This fight cannot go on: it is not on the Timeline.",
            ),
            (CONTINUE_NEEDS_TIMELINE, CONTINUE_NEEDS_TIMELINE),
            (CONTINUE_DISK_CHANGED, CONTINUE_DISK_CHANGED),
        ] {
            assert_eq!(continue_reason(reason, true), reason);
            assert_eq!(continue_reason(reason, false), gone);
            assert!(!continue_reason(reason, false).contains("new run"));
            // FJ4, FK4 (iter-28-R): the sentence stands where Continue fight would be, so each
            // form says that result; `first` with no object is not a result.
            for shown in [
                continue_reason(reason, true),
                continue_reason(reason, false),
            ] {
                assert!(
                    shown.contains("cannot go on") || shown.contains("to continue this fight"),
                    "the reason says the fight cannot go on: {shown}"
                );
                assert!(!shown.ends_with("first."), "{shown}");
                // R23 (iter-29 G160): a reason that says the fight cannot go on says it first.
                if shown.contains("cannot go on") {
                    assert!(shown.starts_with("This fight cannot go on: "), "{shown}");
                }
            }
        }
        // The app starts again with A open, as A was when the app closed. Its steps ended with
        // the close, so Continue fight is the way on, by the rule, though no answer was worked
        // out before: A stays ended, and the next fight still starts from B.
        let mut older = Run::open(a.path().unwrap(), campaign).unwrap();
        assert!(!older.undo_continues());
        older.unend(&mut book);
        assert!(older.ended(), "Continue fight of an older fight");
        assert_eq!(answer(&older), later("A did not go on."));
        assert_eq!(
            older.continue_blocked,
            Some(CONTINUE_LATER),
            "the view says why"
        );
        // Review of PR 666 (P2): the answer says the encounter was deleted only while it is. An
        // empty content index has no encounter for A's source; with none, it is there again.
        older.content = Some(Arc::new(
            crate::lookup::ContentIndex::load(&[], None).unwrap(),
        ));
        older.unend(&mut book);
        assert_eq!(
            answer(&older),
            Some((
                "A did not go on. A later fight or rest was played, and its encounter was deleted."
                    .to_owned(),
                crate::design::Tone::Warning,
            ))
        );
        older.answer_still_stands();
        assert!(
            answer(&older).is_some(),
            "while it is deleted, the answer stands"
        );
        older.content = None;
        older.answer_still_stands();
        assert_eq!(
            answer(&older),
            None,
            "a restored encounter ends the deleted answer"
        );
        b_is_last(&book, &b, "Won, round 1", "Won · Round 1", false);
        // A long rest is later than B, whatever it restored: the DM can change that ruling.
        let rest = book.add_long_rest(played);
        assert_eq!(
            continue_blocked(book.events(), true, b.id),
            Some(CONTINUE_LATER)
        );
        book.set_restores(&rest, false);
        assert_eq!(
            continue_blocked(book.events(), true, b.id),
            Some(CONTINUE_LATER)
        );
        // B does not go on either, while the rest is later.
        let mut refused = Run::open(b.path().unwrap(), campaign).unwrap();
        refused.unend(&mut book);
        assert!(refused.ended());
        assert_eq!(answer(&refused), later("B did not go on."));
        book.reload();
        assert_eq!(continue_blocked(book.events(), true, b.id), None);
        // The answer belongs to its attempt: once the rule gives another reason (none here),
        // the app's next working-out ends it.
        refused.continue_blocked = continue_blocked(book.events(), true, b.id);
        refused.answer_still_stands();
        assert_eq!(answer(&refused), None, "the reason it answered is gone");

        // From History or the plan's played row: B opens from its file and goes on.
        let mut b = Run::open(b.path().unwrap(), campaign).unwrap();
        let mut said = None;
        b.unend(&mut book);
        assert_eq!(answer(&b), None);
        tell(&mut book, &mut said, Some(&mut b), session);
        assert_eq!(standing(&b), Standing::Unfinished);
        b_is_last(&book, &b, "Round 1", "Round 1", true);
        let timeline = temp.path().join(FILE);
        let valid = fs::read(&timeline).unwrap();
        if walk == Walk::Outage {
            fs::write(&timeline, "---\ntimeline_version: [broken\n---\n").unwrap();
            book.reload();
            assert!(book.unreadable().is_some());
        }
        if walk == Walk::Synced {
            // A sheet that changed after the ending. Its value is a fact, and not a step.
            let max = b.row(0).max_hp.unwrap();
            first_sync(&mut b, max, 12);
            assert_eq!(b.row(0).hp(), Some(max - 12));
            tell(&mut book, &mut said, Some(&mut b), session);
        }
        // A round is played, and the fight ends again with another result.
        for _ in 0..3 {
            b.play(Command::Next);
            tell(&mut book, &mut said, Some(&mut b), session);
        }
        b.play(Command::Damage(1, 3));
        tell(&mut book, &mut said, Some(&mut b), session);
        if walk != Walk::Outage {
            b_is_last(&book, &b, "Round 2", "Round 2", true);
        }
        b.play(Command::End("Fled".into()));
        tell(&mut book, &mut said, Some(&mut b), session);
        assert_eq!(standing(&b), Standing::Ended);
        if walk != Walk::Outage {
            b_is_last(&book, &b, "Fled, round 2", "Fled · Round 2", true);
        }
        // Undo goes back through all of it: the ending, the round, and Continue fight, the first
        // step since B opened.
        for step in [
            "Undo: end fight",
            "Undo: 3 damage to Guard 2",
            "Undo: next turn",
            "Undo: next turn",
            "Undo: next turn",
            "Undo: continue fight",
        ] {
            assert_eq!(b.undo_label(), step);
            b.undo();
            tell(&mut book, &mut said, Some(&mut b), session);
        }
        assert_eq!(b.step_count(), 0);
        assert_eq!(standing(&b), Standing::Ended);
        if walk == Walk::Outage {
            // Timeline.md is repaired outside Splat. The open run's last word reaches it.
            fs::write(&timeline, valid).unwrap();
            book.poll(&StateContext::new());
            assert!(book.unreadable().is_none());
        }
        b_is_last(&book, &b, "Won, round 1", "Won · Round 1", true);
        // Close fight, and the file has it.
        tell(&mut book, &mut said, None, session);
        let mut book = {
            let mut book = Book::default();
            book.open(Some(temp.path()));
            book
        };
        b_is_last(&book, &b, "Won, round 1", "Won · Round 1", false);
        assert_eq!(
            continue_blocked(book.events(), true, a.id),
            Some(CONTINUE_LATER)
        );
        // Another copy of Splat rules a long rest after B, and this one has not looked at the
        // disk since. The act reads the Timeline first, so B stays ended.
        let mut other = Book::default();
        other.open(Some(temp.path()));
        // A third copy has a note that waits for its save, so it does not read the file over it.
        let mut noted = Book::default();
        noted.open(Some(temp.path()));
        noted.events_mut()[0].notes = "A note waiting to save".into();
        noted.touch();
        other.add_long_rest(played);
        other.save();
        let mut again = Run::open(b.path().unwrap(), campaign).unwrap();
        again.unend(&mut book);
        assert!(again.ended(), "the act must read the disk first");
        assert_eq!(answer(&again), later("B did not go on."));
        // The file changed under the note, so that copy cannot be sure which fight was played
        // last. The act refuses and keeps the note; the DM's choice on the Timeline settles it.
        again.unend(&mut noted);
        assert!(
            again.ended(),
            "an unsaved note must not skip a later rest on disk"
        );
        assert_eq!(again.continue_blocked, Some(CONTINUE_DISK_CHANGED));
        // #507: bytes that changed under the edit are a warning, settled on the Timeline page.
        assert_eq!(
            answer(&again),
            Some((
                "B did not go on. Timeline.md has unsaved words, and its file changed on disk. \
                 Settle Timeline.md on the Timeline page first."
                    .to_owned(),
                crate::design::Tone::Warning,
            ))
        );
        assert_eq!(noted.events()[0].notes, "A note waiting to save");
        // The save asks too, and the DM's choice settles it: here the file's version, with
        // the note kept for Undo reload.
        noted.save();
        assert!(noted.conflict(), "a save merges nothing");
        noted.reload_keeping_undo();
        assert!(noted.dropped().is_some());
        again.unend(&mut noted);
        assert!(again.ended());
        assert_eq!(answer(&again), later("B did not go on."));
        // #507: a Timeline.md Splat cannot read is an error, fixed on the Timeline page.
        fs::write(&timeline, "---\ntimeline_version: [broken\n---\n").unwrap();
        noted.reload();
        assert!(noted.unreadable().is_some());
        again.unend(&mut noted);
        assert!(again.ended());
        assert_eq!(
            answer(&again),
            Some((
                "B did not go on. Splat cannot read Timeline.md. Fix Timeline.md on the \
                 Timeline page first."
                    .to_owned(),
                crate::design::Tone::Error,
            ))
        );
    }
    #[test]
    fn loot_rolls_after_the_end_and_keeps_each_lines_results_apart() {
        let mut run = run();
        run.setup_details = format!(
            "Ash falls.\n\n## Loot\n\n- 30 gp\n- Roll 2× gems\n- Roll gems\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```"
        );
        let carries = |loot: &str| {
            Some(Changes {
                base: Base::default(),
                overrides: Overrides {
                    loot: Some(loot.into()),
                    ..Overrides::default()
                },
            })
        };
        run.fixture_row(1).changes = carries("Iron key; Roll gems");
        run.fixture_row(2).changes = carries("Silver comb; Roll gems; Roll gems");
        assert!(!run.row(1).stat_changes());
        begin(&mut run);
        let open = |run: &Run| {
            run.holders()
                .into_iter()
                .filter(|holder| holder.open)
                .map(|holder| holder.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(open(&run), ["encounter"]);
        run.play(Command::Damage(1, 1000));
        assert!(run.row(1).loot_ready());
        run.play(Command::End("Won".into()));
        assert_eq!(open(&run), ["encounter", "slot1"]);
        let holders: Vec<_> = run.holders().into_iter().filter(|h| h.open).collect();
        // Both of the encounter's rolls and the guard's, with the standing creature's left out.
        let pending = run.unrolled(&run.holders());
        assert_eq!(pending.ready.len(), 3);
        assert_eq!(run.unrolled(&holders).ready.len(), 3);
        let gems = |text: &str| crate::roll_table::TableRoll {
            key: "gems".into(),
            dice: "1d2".into(),
            typed: None,
            rows: vec![crate::roll_table::RollRow {
                min: 1,
                max: 2,
                text: text.into(),
            }],
        };
        let roll_of = |place: &str, times, text: &str| loot::LootRoll {
            place: place.into(),
            owner: "Ambush".into(),
            roll: gems(text),
            times,
        };
        let roll = |place: &str, times| roll_of(place, times, "Ruby");
        let before = run.log_len();
        // Roll all is one step. The standing creature's loot is rolled too, by its own Roll.
        run.play(Command::Loot(vec![
            roll(&loot::place("encounter", 1), 2),
            roll(&loot::place("slot1", 1), 1),
            roll_of(&loot::place("slot2", 1), 1, "Sapphire"),
        ]));
        assert_eq!(run.log_len(), before + 4);
        // R15: a standing creature's rolled loot is a reward the DM made: `Copy loot` and
        // `Add rewards` both keep it, from one list. Its item and its roll not made stay with
        // it (review of PR 1080).
        let copied = run.loot_markdown(&run.reward_holders());
        let rewards = run.rewards();
        let copied_lines: Vec<&str> = copied
            .lines()
            .filter_map(|line| line.strip_prefix("- "))
            .collect();
        assert_eq!(
            rewards.loot, copied_lines,
            "both outputs have the same lines"
        );
        assert_eq!(
            copied_lines
                .iter()
                .filter(|line| **line == "Sapphire")
                .count(),
            1
        );
        assert!(!copied_lines.contains(&"Silver comb"), "{copied_lines:?}");
        assert_eq!(run.state().loot[&loot::place("encounter", 1)].len(), 2);
        // The other line on the same table has no result of its own yet.
        assert!(!run.state().loot.contains_key(&loot::place("encounter", 2)));
        assert_eq!(run.unrolled(&holders).ready.len(), 1);
        assert!(
            run.loot_markdown(&holders)
                .contains("- Ruby\n- Ruby\n- gems (not rolled)")
        );
        assert!(
            run.apply(Command::Loot(vec![roll(&loot::place("encounter", 1), 1)]))
                .is_err()
        );
        // Undo takes all of them back, and the run is still ended.
        assert!(run.apply(Command::Next).is_err());
        run.undo();
        assert!(run.state().loot.is_empty());
        assert_eq!(run.log_len(), before);
        assert!(run.ended());
        // Undo put the same loot back, but the old button is no longer current.
        run.roll_loot(&pending.ready);
        assert_eq!(
            run.error.take().as_deref(),
            Some("The fight changed. Choose the loot again.")
        );

        // After a close the ending's step is gone, and Continue fight is the way on.
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        // F7: what the saved run gives the session note, read from its file: the encounter's
        // loot and the downed guard's, as Copy loot words them. The guard has no XP that Splat
        // knows, so it is named, and no amount is counted for it; what stood is not counted.
        let path = run.path().unwrap();
        assert!(loot::checked_rewards(path, campaign, Uuid::new_v4(), None).is_err());
        let rewards = loot::checked_rewards(path, campaign, run.id(), None).unwrap();
        assert_eq!(
            rewards.loot,
            [
                "30 gp",
                "2 × gems (not rolled)",
                "gems (not rolled)",
                "Iron key",
                "gems (not rolled)"
            ]
        );
        assert_eq!(rewards.not_rolled, 3);
        assert_eq!(
            rewards.xp_line(),
            (
                format!(
                    "XP 0. XP not known for {}: enter an award here.",
                    run.row(1).name
                ),
                0,
                1
            )
        );
        for (downed, standing, expected) in [
            (
                vec![("Wolf".into(), Some(200)), ("Wolf 2".into(), Some(200))],
                vec![Some(200)],
                (
                    "XP 400 for 2 at 0 HP · 80 each for 5 · 1 still stood (XP 200)",
                    400,
                ),
            ),
            (
                vec![],
                vec![Some(200); 3],
                ("XP 0 · no foe at 0 HP · 3 still stood (XP 600)", 0),
            ),
        ] {
            let awards = loot::Rewards {
                downed,
                standing,
                characters: 5,
                ..Default::default()
            };
            let (words, xp, unknown) = awards.xp_line();
            assert_eq!((words.as_str(), xp, unknown), (expected.0, expected.1, 0));
            assert_eq!(splat_campaign::note::first_number(&words), Some(expected.1));
        }
        let mut reopened = close_and_reopen(&mut run, campaign);
        assert!(!reopened.undo_continues());
        // After a loot roll, Undo names the roll, and Continue fight takes the ending away.
        let rolled = loot::place("encounter", 1);
        reopened.play(Command::Loot(vec![roll(&rolled, 2)]));
        assert!(!reopened.undo_continues());
        let ended = serde_json::to_value(reopened.state()).unwrap();
        let turn = (reopened.state().cursor, reopened.state().round);
        // Another row is selected, as after a look at the final state.
        reopened.page.select_row(2);
        assert_ne!(reopened.state().order[reopened.state().cursor], 2);
        reopened.run_command(Command::Continue);
        assert!(reopened.error.is_none(), "{:?}", reopened.error);
        assert_eq!(reopened.state().phase, Phase::Running);
        assert_eq!((reopened.state().cursor, reopened.state().round), turn);
        assert_eq!(Some(reopened.page.selected()), reopened.current());
        assert_eq!(reopened.undo_label(), "Undo: continue fight");
        assert_eq!(reopened.state().loot[&rolled].len(), 2, "its loot stays");
        // The Encounters lists sort a run by this: unfinished again, so its encounter leaves
        // Ready, and ended again after Undo.
        let standing = |run: &Run| run.info(PathBuf::new(), None, true).standing;
        assert_eq!(standing(&reopened), Standing::Unfinished);
        assert!(reopened.last_log().starts_with("Fight continued."));
        // Play goes on, and a second ending is an ending like the first.
        reopened.play(Command::Next);
        reopened.undo();
        // Undo of Continue fight gives the ended fight back whole.
        let mut closed = reopened;
        closed.undo();
        assert_eq!(standing(&closed), Standing::Ended);
        assert_eq!(serde_json::to_value(closed.state()).unwrap(), ended);
        assert_eq!(closed.undo_label(), "Undo: 2 loot rolls on gems");
        closed.run_command(Command::Continue);
        // The next ending starts from the outcome of the ending that went.
        assert_eq!(closed.outcome_before_continue(), Some("Won"));
        closed.play(Command::End("Lost".into()));
        assert_eq!(
            closed.state().phase,
            Phase::Ended {
                outcome: "Lost".into()
            }
        );
        assert!(closed.undo_continues());
        assert_eq!(closed.state().loot[&rolled].len(), 2);
        // An ending with no outcome given leaves the field empty for the next one.
        closed.undo();
        closed.play(Command::End(String::new()));
        assert_eq!(
            closed.last_log(),
            &format!("Ended in round {}.", closed.state().round)
        );
        closed.run_command(Command::Continue);
        assert_eq!(closed.outcome_before_continue(), None);
        closed.play(Command::End("Undecided".into()));
        closed.run_command(Command::Continue);
        assert_eq!(closed.outcome_before_continue(), Some("Undecided"));

        // The same with the Timeline, the plan row and the next fight's HP.
        the_fight_played_last_goes_on(Walk::Plain);
        the_fight_played_last_goes_on(Walk::Outage);
    }

    #[test]
    fn arrival_identity_and_round_survive_a_restart_and_undo_clears_them() {
        let mut run = started();
        let group = guard_group("Reserve", 2);
        let id = group.id;
        run.play(Command::AddGroup(group.clone(), Some(9)));
        assert_eq!(
            run.arrival_now(),
            Some(Arrival::Joined),
            "the newest step owns the arrival"
        );
        assert_eq!(run.group_joined(&group), Some(1), "arrival panel round");
        let last_arrival_round = |run: &Run| {
            let last = run
                .state()
                .participants
                .last()
                .expect("a participant joined");
            last.added_from.as_ref().expect("arrival details").round
        };
        assert_eq!(last_arrival_round(&run), 1);
        assert!(run.arrivals_in_run().contains_key(&id));
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(run.arrivals_in_run(), reopened.arrivals_in_run());
        assert_eq!(last_arrival_round(&reopened), 1);
        run.open_initiative(3);
        run.undo();
        assert_eq!(
            run.page.focus, None,
            "Undo drops the departing row’s focus request"
        );
        assert!(!run.arrivals_in_run().contains_key(&id));
        assert_eq!(run.participant_count(), 3);
    }

    #[test]
    fn an_npc_joins_the_fight_under_their_own_name_and_undo_removes_them() {
        let mut run = run();
        let before = run.participant_count();
        let mut npc = creature();
        npc.name = "Ashori Deepcut".into();
        let group = crate::world::npc_group(&npc, &creature(), "enemies");
        run.add_group(group, Some(11)).unwrap();
        let added = run.state().participants.last().unwrap();
        assert_eq!(added.name, "Ashori Deepcut");
        assert_eq!(added.side, "enemies");
        assert_eq!(added.initiative, Some(11));
        assert_eq!(run.participant_count(), before + 1);
        let npc = run.state().participants.last().unwrap();
        // Its row says `as Guard` and no change (`roster::parts`).
        assert!(npc.named_stat_block() && npc.definition.name == "Guard");
        assert!(!npc.stat_changes());
        run.undo();
        assert_eq!(run.participant_count(), before);
    }

    // ---- Encounter groups ------------------------------------------------------------
    pub(super) fn guard_group(name: &str, count: u64) -> Arc<RunGroup> {
        group_of(
            name,
            "enemies",
            vec![(creature(), count, Overrides::default())],
        )
    }
    fn group_of(name: &str, side: &str, members: Vec<(Entry, u64, Overrides)>) -> Arc<RunGroup> {
        let group = RunGroup::empty(Uuid::new_v4(), format!("{name}.md"), name.into());
        Arc::new(RunGroup {
            side: side.into(),
            members: members
                .into_iter()
                .map(|(entry, count, overrides)| GroupMember {
                    entry: Arc::new(entry),
                    count,
                    overrides,
                })
                .collect(),
            ..group
        })
    }
    fn changed(text: &str) -> Overrides {
        Overrides::parse(&serde_yaml_ng::from_str(text).unwrap()).unwrap()
    }
    fn beast() -> Entry {
        Entry::parse("beast.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Beast\nsplat_creature: {{type: beast}}\nsplat_stats:\n  max_hp: {{value: 40}}\n  armor_class: {{value: 12}}\n  initiative: {{value: -1}}\n  speed: {{value: 40}}\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap()
    }
    fn names(run: &Run, range: std::ops::Range<usize>) -> Vec<String> {
        run.state().participants[range]
            .iter()
            .map(|p| p.name.clone())
            .collect()
    }
    #[test]
    fn a_group_added_in_setup_gets_fresh_keys_full_hp_and_one_roll() {
        let mut run = run();
        run.fixture_state().random = Random::controlled([10]);
        run.play(Command::AddGroup(guard_group("Wave", 2), None));
        assert_eq!(run.participant_count(), 5);
        // A group's name already names its rows; only a creature added by hand counts them.
        assert_eq!(run.undo_label(), "Undo: add Wave");
        let added = &run.state().participants[3..];
        assert_eq!(names(&run, 3..5), vec!["Guard 4", "Guard 5"]);
        for p in added {
            assert_eq!(p.hp(), p.max_hp, "full HP, not the creature's starting 17");
            assert_eq!(p.side, "enemies");
            assert_eq!(p.initiative, Some(12), "10 and the bonus of 2");
            assert!(p.npc && p.present);
            assert_eq!(p.added_from.as_ref().unwrap().group, "Wave");
        }
        assert_ne!(added[0].key, added[1].key);
        assert!(
            run.state().participants[..3]
                .iter()
                .all(|p| p.key != added[0].key)
        );
        // Setup keeps the order sorted, with no total last.
        assert_eq!(run.state().order[..2], [3, 4]);
        let log = run.last_log();
        assert!(
            log.contains("Wave") && log.contains("Guard 4") && log.contains("10 + 2 = 12"),
            "{log}"
        );
        // Combat can begin with them in it.
        for i in 0..3 {
            run.play(Command::Initiative(i, Some(5)));
        }
        run.play(Command::Begin);
        assert_eq!(run.current(), Some(3));
    }
    #[test]
    fn a_group_added_mid_round_takes_its_place_and_the_current_turn_stays() {
        let mut run = started();
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        run.play(Command::AddGroup(guard_group("Later", 2), Some(12)));
        assert_eq!(run.state().order, vec![0, 1, 3, 4, 2]);
        assert_eq!(run.current(), Some(1), "the current turn stays current");
        assert_eq!(run.next_up(), Some(3), "they act this round");
        // A higher total is past this round's cursor: they wait for the next round.
        run.play(Command::AddGroup(guard_group("Earlier", 1), Some(18)));
        assert_eq!(run.state().order, vec![0, 5, 1, 3, 4, 2]);
        assert_eq!(run.current(), Some(1));
        let seen: Vec<_> = (0..6)
            .map(|_| {
                run.play(Command::Next);
                (run.state().round, run.current().unwrap())
            })
            .collect();
        assert_eq!(
            seen,
            vec![(1, 3), (1, 4), (1, 2), (2, 0), (2, 5), (2, 1)],
            "each acts once a round, in place"
        );
    }
    #[test]
    fn arrival_tie_can_move_before_and_undo_keeps_the_current_turn() {
        let mut run = started();
        run.play(Command::Next);
        run.play(Command::AddGroup(guard_group("Tied", 2), Some(15)));
        let frame = crate::design::outcome::PaneFrame::new();
        let mut messages = crate::design::outcome::Messages::new();
        run.arrival_lines(&mut messages, &frame);
        let lines = messages.into_plain();
        let notice = &lines.first().unwrap().words;
        assert!(
            notice.contains("If you move Tied ahead of ")
                && notice.ends_with("it acts next round."),
            "{notice}"
        );
        assert_arrival_wraps(notice);
        assert!(run.last_log().contains("Tied with"));
        assert!(
            run.last_log().contains("at\u{a0}15, placed after."),
            "iter6-B-FT4: the tie uses a comma"
        );
        assert!(!run.undo_label().contains("placed after"));
        let after = vec![0, 1, 3, 4, 2];
        assert_eq!(run.state().order, after);
        assert_eq!(run.next_up(), Some(3));
        let current = run.current();
        run.play(Command::MoveArrivalBefore(3, 1));
        // FH6: the move names the arrival as its `joined at` message does: the group.
        assert_eq!(
            run.undo_label(),
            format!("Undo: move Tied before {}", run.row(1).name)
        );
        assert!(
            run.last_log().starts_with("Tied moved before "),
            "iter-24-R-FH6: {:?}",
            run.state().log.last()
        );
        assert_eq!(run.state().order, vec![0, 3, 4, 1, 2]);
        assert_eq!(run.current(), current);
        run.undo();
        assert_eq!(run.state().order, after);
        assert_eq!(run.current(), current);
        // Two groups with one name: the first member tells them apart.
        run.play(Command::AddGroup(guard_group("Tied", 2), Some(15)));
        let fifth = run.row(5).name.clone();
        run.play(Command::MoveArrivalBefore(5, 3));
        let moved = run.last_log().clone();
        assert!(
            moved.starts_with(&format!("Tied ({fifth}) moved before ")),
            "iter-24-R-FH6-twin: {moved}"
        );
        assert!(
            run.undo_label()
                .starts_with(&format!("Undo: move Tied ({fifth}) before "))
        );
        run.undo();
        run.undo();
        // Creatures added by hand: the move names them all, as their message does.
        let mut ghost = form("Ghost", "22");
        ghost.total = "15".into();
        ghost.count = "2".into();
        add_from(&mut run, &ghost, &[]);
        let first = run.participant_count() - 2;
        run.play(Command::MoveArrivalBefore(first, 1));
        let moved = run.last_log().clone();
        assert!(
            moved.starts_with("Ghost 1 and Ghost 2 moved before "),
            "iter-24-R-FH6-by-hand: {moved}"
        );
        run.undo();
        run.undo();
        // A group with one joining member is still the group, not that member.
        run.play(Command::AddGroup(guard_group("Lone", 1), Some(15)));
        let first = run.participant_count() - 1;
        run.play(Command::MoveArrivalBefore(first, 1));
        let moved = run.last_log().clone();
        assert!(
            moved.starts_with("Lone moved before "),
            "iter-24-R-FH6-one-member: {moved}"
        );
    }

    #[test]
    fn sheet_notice_counts_characters_in_a_combined_update() {
        let mut run = run();
        let first = run.row(0).name.clone();
        let second = run.row(1).name.clone();
        run.note_sync_changes(
            &[format!(
                "{first} HP 20 → 18, temp HP 2 → 0, {second} HP 20 → 10"
            )],
            &[],
        );
        assert_eq!(run.notice_changes, 2);
        assert_eq!(
            run.notice_summary.as_deref(),
            Some(
                format!("{first}’s sheet changed: HP 20 → 18, temp HP 2 → 0 and 1 more sheet")
                    .as_str()
            )
        );
        assert!(run.last_log().contains(&format!("{second} HP 20 → 10")));
    }

    #[test]
    fn moving_an_arrival_before_a_shared_roll_keeps_both_blocks_and_waits() {
        let mut run = started();
        run.play(Command::AddGroup(guard_group("First wave", 2), Some(15)));
        run.play(Command::AddGroup(guard_group("Second wave", 2), Some(15)));
        assert_arrival_wraps(run.last_log());
        assert!(run.last_log().contains("Tied with First wave"));
        // The last tied member used to split First wave when targeted.
        while run.current() != Some(3) {
            run.play(Command::Next);
        }
        let current = run.current();
        let order = run.state().order.clone();
        run.play(Command::MoveArrivalBefore(5, 4));
        assert_arrival_wraps(run.last_log());
        assert_eq!(run.state().order, vec![0, 1, 5, 6, 3, 4, 2]);
        assert_eq!(run.current(), current);
        assert!(run.last_log().contains(&format!(
            "moved before {} at\u{a0}15. It acts next round.",
            run.row(3).name
        )));
        run.undo();
        assert_eq!(run.state().order, order);
        assert_eq!(run.current(), current);
    }

    #[test]
    fn the_same_group_can_be_added_twice_with_separate_creatures() {
        let mut run = started();
        let wave = guard_group("Wave", 2);
        run.fixture_state().random = Random::controlled([3, 9]);
        run.play(Command::AddGroup(wave.clone(), None));
        run.play(Command::AddGroup(wave, None));
        assert_eq!(run.participant_count(), 7);
        assert_eq!(
            names(&run, 3..7),
            vec!["Guard 4", "Guard 5", "Guard 6", "Guard 7"]
        );
        let keys: BTreeMap<_, _> = run
            .state()
            .participants
            .iter()
            .map(|p| (&p.key, ()))
            .collect();
        assert_eq!(keys.len(), 7, "every key is its own");
        assert_eq!(run.row(3).initiative, Some(5));
        assert_eq!(run.row(5).initiative, Some(11), "its own roll");
        run.play(Command::Damage(3, 6));
        assert_eq!(run.row(3).hp(), Some(17), "3 temporary HP took some");
        assert_eq!(run.row(5).hp(), Some(20), "its own HP");
    }
    #[test]
    fn a_display_name_cannot_share_a_number_given_to_a_duplicate() {
        let entry = creature();
        let slot = |key: &str, overrides: &Overrides| {
            Participant::with_overrides(
                key.into(),
                "enemies".into(),
                entry.clone(),
                &Mapping::new(),
                overrides,
                true,
            )
            .unwrap()
        };
        let plain = Overrides::default();
        let run = Run::new(
            Uuid::new_v4(),
            "Clash".into(),
            vec![
                slot("a", &plain),
                slot("b", &plain),
                slot("c", &changed("{name: Guard 2}")),
            ],
            String::new(),
        )
        .unwrap();
        assert_eq!(names(&run, 0..3), vec!["Guard 1", "Guard 3", "Guard 2"]);
    }
    #[test]
    fn names_in_one_addition_never_match_each_other() {
        let mut run = run();
        run.play(Command::AddGroup(
            group_of(
                "Clash",
                "enemies",
                vec![
                    (creature(), 2, changed("{name: Rival}")),
                    (creature(), 1, changed("{name: Rival 2}")),
                ],
            ),
            Some(3),
        ));
        let added = names(&run, 3..6);
        let unique: std::collections::BTreeSet<_> = added.iter().collect();
        assert_eq!(unique.len(), 3, "{added:?}");
    }
    #[test]
    fn numbers_go_on_from_names_already_in_the_fight_and_a_lone_name_stays_plain() {
        let mut run = Run::new(
            Uuid::new_v4(),
            "One".into(),
            vec![
                Participant::new("a".into(), "enemies".into(), beast(), &Mapping::new(), true)
                    .unwrap(),
            ],
            String::new(),
        )
        .unwrap();
        run.play(Command::AddGroup(
            group_of("Pack", "enemies", vec![(beast(), 2, Overrides::default())]),
            Some(3),
        ));
        assert_eq!(names(&run, 0..3), vec!["Beast", "Beast 2", "Beast 3"]);
        run.play(Command::AddGroup(
            group_of(
                "Alone",
                "enemies",
                vec![(creature(), 1, Overrides::default())],
            ),
            Some(3),
        ));
        assert_eq!(run.row(3).name, "Guard", "no other Guard, so no number");
        run.play(Command::AddGroup(
            group_of(
                "Renamed",
                "enemies",
                vec![(creature(), 2, changed("{name: Rival}"))],
            ),
            Some(3),
        ));
        assert_eq!(names(&run, 4..6), vec!["Rival 1", "Rival 2"]);
    }
    #[test]
    fn undo_takes_a_group_back_whole_and_its_dice_with_it() {
        let mut run = started();
        run.play(Command::Next);
        let before_log = run.state().log.clone();
        let before_order = run.state().order.clone();
        run.fixture_state().random = Random::controlled([10, 4]);
        run.play(Command::AddGroup(guard_group("Wave", 2), None));
        assert_eq!(run.undo_label(), "Undo: add Wave");
        // Words typed for a row that the Undo takes away, not sent yet.
        let wave = run.row(4).key.clone();
        run.note_fields
            .insert(wave.clone(), "Flank the door".into());
        run.tag_fields.insert(wave.clone(), "Red".into());
        run.heal_fields.insert(wave.clone(), "3".into());
        run.effect_fields.entry(wave.clone()).or_default().words = "Prone".into();
        let typed = |run: &Run| {
            (
                run.note_fields.get(&wave).cloned(),
                run.tag_fields.get(&wave).cloned(),
                run.heal_fields.get(&wave).cloned(),
                run.effect_fields
                    .get(&wave)
                    .map(|field| field.words.clone()),
            )
        };
        let words = typed(&run);
        run.page.select_row(4);
        run.setup_inputs.insert(4, "7".into());
        run.syncs
            .insert(4, crate::combat_sync::CombatSync::default());
        run.sheet_for = Some(4);
        run.undo();
        assert_eq!(run.participant_count(), 3);
        assert_eq!(run.state().order, before_order);
        assert_eq!(run.state().log, before_log);
        assert_eq!(run.current(), Some(1));
        assert_eq!(
            run.page.selected, 1,
            "a row that went away moves to the current turn"
        );
        assert!(run.setup_inputs.is_empty() && run.syncs().is_empty());
        assert_eq!(run.sheet_for, None);
        assert_eq!(run.undo_label(), "Undo: next turn");
        // Redo brings the rows back with the words typed for them.
        run.redo();
        assert_eq!(run.row(4).key, wave);
        assert_eq!(typed(&run), words, "the row's unsent words come back");
        run.undo();
        // Undo also restores the consumed die, without resetting the source.
        run.play(Command::AddGroup(guard_group("Wave", 1), None));
        assert_eq!(run.row(3).initiative, Some(12));
        // Undo steps back through later steps first, in order.
        run.play(Command::Next);
        run.undo();
        run.undo();
        assert_eq!(run.participant_count(), 3);
    }
    fn known_wolf() -> Arc<RunCreature> {
        let mut entry = creature();
        entry.name = "Wolf".into();
        Arc::new(RunCreature {
            npc_stat: None,
            entry: Arc::new(entry),
            source: None,
            lower: "wolf".into(),
            detail: "A wolf".into(),
            hp_missing: false,
        })
    }
    fn form(query: &str, hp: &str) -> ad_hoc::AdHoc {
        ad_hoc::AdHoc {
            query: query.into(),
            hp: hp.into(),
            ..Default::default()
        }
    }
    fn add_from(run: &mut Run, form: &ad_hoc::AdHoc, known: &[Arc<RunCreature>]) {
        let checked = form.check(known).unwrap();
        run.play(Command::AddCreature(
            form.group(checked),
            view::arrival_total(&form.total).unwrap(),
        ));
    }

    #[test]
    fn a_creature_made_up_at_the_table_joins_is_undone_and_stays_in_the_saved_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let before = run.participant_count();
        let ghosts = || {
            let mut ghost = form("  Ghost of the Mill ", "22");
            ghost.ac = "14".into();
            ghost.total = "9".into();
            ghost.count = "2".into();
            ghost
        };
        let limit = "é".repeat(120);
        run.ad_hoc = form(&format!("{limit}y"), "22");
        run.add_creature_from_form();
        let refused = run.participant_count() == before
            && run.ad_hoc.query == format!("{limit}y")
            && run
                .creature_add()
                .blocked()
                .is_some_and(|why| why.contains("120"));
        run.ad_hoc.query.pop();
        assert!(
            refused && run.creature_add().blocked().is_none(),
            "keep 121 characters for correction, accept 120"
        );
        let ghost = ghosts();
        let first = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_owned();
        let file = fs::read(&path).unwrap();
        fs::write(&path, b"outside").unwrap();
        run.ad_hoc = ghosts();
        run.add_creature_from_form();
        let kept = run.has_disk_conflict()
            && run.participant_count() == before
            && run.ad_hoc.query == ghost.query
            && run.ad_hoc.total == ghost.total;
        fs::write(&path, file).unwrap();
        run.add_creature_from_form();
        assert!(
            kept && run.ad_hoc.query.is_empty()
                && Run::open(&path, first).unwrap().state().participants.len() == before + 2,
            "the creature form survives refusal and writes both rows on retry"
        );
        let p = run.row(before);
        assert_eq!(p.name, "Ghost of the Mill 1");
        assert_eq!(
            (p.hp(), p.max_hp, p.armor_class),
            (Some(22), Some(22), Some(14))
        );
        assert_eq!(p.initiative, Some(9));
        assert_eq!(p.side, "enemies");
        assert!(p.changes.is_none(), "nothing here replaces a stat block");
        assert_eq!(p.added_from.as_ref().unwrap().group, "");
        assert!(run.last_log().starts_with(ONE_ADDED));
        // Undo names every row the step added, with the count the button said.
        assert_eq!(run.undo_label(), "Undo: add 2 × Ghost of the Mill");
        run.undo();
        assert_eq!(run.participant_count(), before);
        add_from(&mut run, &ghost, &[]);
        let reopened = close_and_reopen(&mut run, first);
        let p = &reopened.state().participants[before + 1];
        assert_eq!(p.name, "Ghost of the Mill 2");
        assert_eq!(p.max_hp, Some(22));
        assert_eq!(p.definition.name, "Ghost of the Mill");
        run.undo();
        assert_eq!(run.participant_count(), before);
        assert_eq!(run.state().order.len(), before);

        // Only one place remains for the two creatures in the form.
        let count = (MAX_PARTICIPANTS - before - 1) as u64;
        run.play(Command::AddGroup(guard_group("Wave", count), Some(8)));
        run.page.focus = None;
        run.page.beside(true, false, false);
        run.ad_hoc = ghost;
        let words = serde_json::to_value(&run.ad_hoc).unwrap();
        run.add_creature_from_form();
        assert_eq!(
            (serde_json::to_value(&run.ad_hoc).unwrap(), run.page.focus),
            (words, None),
            "refused creature keeps form and focus"
        );
    }

    #[test]
    fn recovering_run_inputs_never_plays_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        let first = run.row(0).key.clone();
        let second = run.row(1).key.clone();
        run.tag_fields.insert(first.clone(), "Blue".into());
        run.inline_totals.insert(first.clone(), "1.5".into());
        run.inline_totals.insert(second.clone(), "25".into());
        run.correct_totals.insert(second.clone(), "19".into());
        run.effect_fields.entry(second.clone()).or_default().words = "Invisible".into();
        run.note_fields.insert(first, "Watch the door".into());
        run.note_fields.insert(second.clone(), "Wait here".into());
        run.ad_hoc = form("wo", "12x");
        let wolf = known_wolf();
        run.ad_hoc.picked = Some(wolf.clone());
        run.outcome = "A truce".into();
        run.recover(&mut drafts);
        // A late Escape from the first field cannot cancel a newer edit of this row.
        run.open_initiative(1);
        let old = run.inline_initiative(1).unwrap();
        old.handle(&mut run, view::InitiativeEvent::Blur);
        run.open_initiative(1);
        old.handle(&mut run, view::InitiativeEvent::Cancel);
        assert_eq!(run.total_draft(1), Some("25"));
        let current = run.inline_initiative(1).unwrap();
        current.handle(&mut run, view::InitiativeEvent::Cancel);
        assert_eq!(run.total_draft(1), None);
        assert_eq!(run.total_draft(0), Some("1.5"));
        assert_eq!(
            run.correct_total_text(1),
            "19",
            "Escape keeps the separate Correct edit"
        );
        // Add reached the run file but the new draft checkpoint never ran.
        run.run_command(Command::Note(0, "Watch the door".into()));
        let mut reopened = close_and_reopen(&mut run, campaign);
        drafts.restart();
        reopened.recover(&mut drafts);
        assert_eq!(reopened.state().log.len(), run.log_len());
        assert_eq!(reopened.row(0).notes, "Watch the door");
        assert!(reopened.row(1).notes.is_empty());
        assert!(reopened.tag_fields.is_empty());
        assert!(reopened.correct_totals.is_empty());
        assert!(reopened.inline_totals.is_empty());
        assert_eq!(reopened.row(1).initiative, Some(15));
        assert_eq!(reopened.effect_fields[&second].words, "Invisible");
        assert_eq!(reopened.note_fields, [(second, "Wait here".into())].into());
        assert_eq!(
            reopened.ad_hoc.picked.as_ref().unwrap().entry.id,
            wolf.entry.id
        );
        assert_eq!(reopened.ad_hoc.hp, "12x");
        assert_eq!(reopened.outcome, "A truce");
        assert!(!reopened.ended());

        reopened.ad_hoc.hp = "12".into();
        reopened.ad_hoc.total = "8".into();
        reopened.recover(&mut drafts);
        reopened.add_creature_from_form();
        let mut after_add = close_and_reopen(&mut reopened, campaign);
        drafts.restart();
        after_add.recover(&mut drafts);
        assert_eq!(after_add.state().participants.len(), 4);
        assert!(
            after_add.ad_hoc.picked.is_none(),
            "the creature joined once"
        );
        assert_eq!(after_add.note_fields, reopened.note_fields);
        let original = after_add.path().unwrap().to_owned();
        after_add.save_as_new_run().unwrap();
        after_add.recover(&mut drafts);
        drafts.restart();
        let mut old = Run::open(&original, campaign).unwrap();
        old.recover(&mut drafts);
        assert!(
            old.note_fields.is_empty(),
            "the original no longer owns the draft"
        );
        let mut copy = Run::open(after_add.path().unwrap(), campaign).unwrap();
        copy.recover(&mut drafts);
        assert_eq!(copy.note_fields, reopened.note_fields);

        copy.open_initiative(1);
        let edit = copy.inline_initiative(1).unwrap();
        edit.handle(&mut copy, view::InitiativeEvent::Edit("18"));
        edit.handle(&mut copy, view::InitiativeEvent::Blur);
        copy.edit_correct_total(1, "18");
        copy.submit_correct_total(1);
        assert_eq!(copy.state().participants[1].initiative, Some(18));
        assert_eq!(
            copy.total_draft(1),
            None,
            "matching initiative drafts end together"
        );
        assert_eq!(copy.total_draft(0), None);
    }

    #[test]
    fn a_creature_found_in_the_campaign_keeps_its_values_unless_the_dm_types_others() {
        let known = [known_wolf()];
        let mut run = started();
        let before = run.participant_count();
        // The whole name typed is the same as choosing it, and has what it needs.
        let mut wolf = form("WOLF", "");
        wolf.total = "5".into();
        add_from(&mut run, &wolf, &known);
        assert_eq!(run.undo_label(), "Undo: add Wolf", "one row has no count");
        let p = run.row(before);
        assert_eq!(p.max_hp, Some(20));
        assert!(p.changes.is_none());
        let mut changed = form("", "31");
        changed.picked = Some(known[0].clone());
        changed.ac = "9".into();
        changed.total = "5".into();
        add_from(&mut run, &changed, &known);
        let p = run.state().participants.last().unwrap();
        assert_eq!((p.max_hp, p.armor_class), (Some(31), Some(9)));
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(
            changes.base.max_hp,
            Some(20),
            "the change shows what it replaced"
        );
        // The same number the entry has is no change.
        let mut same = form("", "20");
        same.picked = Some(known[0].clone());
        same.total = "5".into();
        add_from(&mut run, &same, &known);
        assert!(run.state().participants.last().unwrap().changes.is_none());
        // iter-27-R FJ5: Lookup's `Add to fight` takes the same step with no typed values: one
        // Wolf joins with its own HP and a rolled initiative, and Undo takes only it away.
        let rows = run.participant_count();
        let wolf = known[0].entry.clone();
        assert_eq!(run.add_to_fight_reason(&wolf), None);
        run.add_entry_to_fight(wolf.clone(), None).unwrap();
        assert_eq!(run.participant_count(), rows + 1, "iter-27-R-FJ5");
        let p = run.state().participants.last().unwrap();
        assert_eq!((p.max_hp, p.side.as_str()), (Some(20), "enemies"));
        assert!(p.initiative.is_some() && p.changes.is_none());
        assert!(
            run.undo_label().starts_with("Undo: add Wolf"),
            "{}",
            run.undo_label()
        );
        run.undo();
        assert_eq!(run.participant_count(), rows, "iter-27-R-FJ5 Undo");
        // An NPC joins under its own name with that stat block, as World's form adds it.
        let mut npc = creature();
        npc.name = "Captain Varra Black".into();
        npc.kind = "npc".into();
        run.add_entry_to_fight(wolf.clone(), Some(&npc)).unwrap();
        assert!(
            run.state()
                .participants
                .iter()
                .any(|p| p.name.starts_with("Captain Varra Black")),
            "iter-27-R-FJ5 NPC"
        );
        run.undo();
        assert_eq!(run.participant_count(), rows);
        // A stat block with no maximum HP cannot join without a typed HP: the reason says
        // where, and nothing joins.
        let mut no_hp = (*wolf).clone();
        if let Some(stats) = no_hp
            .fields
            .get_mut("splat_stats")
            .and_then(|stats| stats.as_mapping_mut())
        {
            stats.remove("max_hp");
        }
        let reason = run.add_entry_to_fight(Arc::new(no_hp), None).unwrap_err();
        assert!(reason.contains("Arrivals"), "{reason}");
        assert_eq!(run.participant_count(), rows);
        // An ended fight takes none.
        run.play(Command::End("Won".into()));
        assert!(run.add_entry_to_fight(wolf, None).is_err());
        assert_eq!(run.participant_count(), rows);
    }

    #[test]
    fn a_search_shows_the_whole_name_first_then_names_that_start_with_it() {
        let named = |name: &str| {
            Arc::new(RunCreature {
                npc_stat: None,
                entry: Arc::new(creature()),
                source: None,
                lower: name.into(),
                detail: String::new(),
                hp_missing: false,
            })
        };
        let known = [
            named("cinder wolf"),
            named("dire wolf"),
            named("wolf spider"),
            named("wolf"),
            named("young werewolf"),
        ];
        let mut run = run();
        run.set_creatures(&Arc::new(ad_hoc::RunCreatures::new(known.into())));
        run.ad_hoc.query = "  WoLF ".into();
        let (matches, _) = run.creature_matches();
        let found: Vec<_> = matches
            .iter()
            .map(|creature| creature.lower.as_str())
            .collect();
        assert_eq!(
            found,
            [
                "wolf",
                "wolf spider",
                "cinder wolf",
                "dire wolf",
                "young werewolf"
            ]
        );
    }

    #[test]
    fn an_ended_fight_takes_no_arrivals_and_an_undo_of_the_ending_does() {
        let mut run = run();
        assert!(run.takes_arrivals(), "setup can take them");
        begin(&mut run);
        assert!(run.takes_arrivals());
        run.play(Command::End("Won".into()));
        assert!(!run.takes_arrivals());
        run.undo();
        assert!(run.takes_arrivals());
    }

    #[test]
    fn a_creature_form_says_what_it_still_needs() {
        let known = [known_wolf()];
        let error = |form: ad_hoc::AdHoc| form.check(&known).err().unwrap();
        assert!(error(form("", "")).contains("Find or name"));
        assert!(error(form("Ghost", "")).contains("Type its HP"));
        assert!(error(form("Ghost", "0")).contains("HP must be"));
        let mut many = form("Ghost", "5");
        many.count = "0".into();
        assert!(error(many).contains("Count must be"));
        let mut armor = form("Ghost", "5");
        armor.ac = "1001".into();
        assert!(error(armor).contains("AC must be"));
        let mut blank = creature();
        blank.fields.clear();
        let unknown = [Arc::new(RunCreature {
            npc_stat: None,
            entry: Arc::new(blank),
            source: None,
            lower: "blank".into(),
            detail: String::new(),
            hp_missing: false,
        })];
        let mut no_hp = form("", "");
        no_hp.picked = Some(unknown[0].clone());
        let error = no_hp.check(&unknown).err().unwrap();
        assert!(error.contains("no maximum HP"), "{error}");

        // A late member has no HP override and cannot join without a maximum.
        let mut run = started();
        let id = unknown[0].entry.id;
        run.party = Some(Arc::new(unknown.to_vec()));
        run.page.focus = None;
        run.page.beside(true, false, false);
        run.member_totals.insert(id, "12".into());
        run.member_joins(id, None);
        let total = run.member_totals.get(&id).map(String::as_str);
        assert_eq!(
            (total, run.page.focus),
            (Some("12"), None),
            "refused member keeps total and focus"
        );
    }

    #[test]
    fn an_added_creature_counts_as_the_dms_step_and_follows_the_side_rule() {
        let mut run = run();
        run.initiative.grouping = Grouping::BySide;
        begin(&mut run);
        let side_total = run.row(0).initiative;
        let fact = run.timeline_fact();
        run.ad_hoc = form("Ghost", "5");
        assert_eq!(run.creature_add().blank.placeholder(), "Side");
        run.ad_hoc.total = "x".into();
        assert!(
            run.creature_add()
                .blocked()
                .unwrap()
                .contains("side’s initiative")
        );
        run.ad_hoc.total.clear();
        add_from(&mut run, &form("Ghost", "5"), &[]);
        assert!(run.timeline_fact().played_since(&fact));
        assert_eq!(
            run.state().participants.last().unwrap().initiative,
            side_total,
            "by side, it takes its side's initiative with no roll"
        );
    }

    #[test]
    fn a_saved_run_reopens_with_added_groups_and_their_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        run.play(Command::AddGroup(
            group_of(
                "Rivals",
                "rivals",
                vec![(
                    creature(),
                    1,
                    changed(
                        "{name: Captain, max_hp: {add: 10}, attack_bonus: {add: 1}, note: Sealed}",
                    ),
                )],
            ),
            Some(12),
        ));
        run.play(Command::Next);
        run.play(Command::Damage(3, 4));
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        let p = reopened.row(3);
        assert_eq!(p.name, "Captain");
        assert_eq!(p.side, "rivals");
        assert_eq!((p.hp(), p.max_hp), (Some(29), Some(30)));
        assert_eq!(p.initiative, Some(12));
        assert_eq!(p.added_from.as_ref().unwrap().group, "Rivals");
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(changes.base.max_hp, Some(20));
        assert_eq!(changes.overrides.attack_bonus, Some(1));
        assert_eq!(reopened.state().order, run.state().order);
        assert!(
            reopened
                .state()
                .log
                .iter()
                .any(|line| line.contains("Rivals"))
        );
        // A step after the reopening saves and opens again.
        reopened.play(Command::Next);
        reopened.save().unwrap();
        let again = Run::open(reopened.path().unwrap(), campaign).unwrap();
        assert_eq!(again.row(3).name, "Captain");
        assert_eq!(again.current(), reopened.current());
    }
    #[test]
    fn a_run_offers_its_encounters_groups_and_those_for_any_encounter() {
        let (arena, other) = (Uuid::new_v4(), Uuid::new_v4());
        let owned = |name: &str, owner: Uuid| {
            let mut group = (*guard_group(name, 1)).clone();
            group.encounter = Some(owner);
            Arc::new(group)
        };
        let groups = [
            guard_group("Free", 1),
            owned("Mine", arena),
            owned("Theirs", other),
        ];
        let names =
            |list: &[Arc<RunGroup>]| list.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            groups[2].blocked_for(Some(arena)),
            Some("This group belongs to a different encounter.")
        );
        let offered = OfferedGroups::of(&groups, arena);
        assert_eq!(names(&offered.own), ["Mine"]);
        assert_eq!(names(&offered.any), ["Free"]);
    }

    #[test]
    fn a_saved_run_keeps_its_encounter() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let encounter = Uuid::new_v4();
        let participant = Participant::new(
            "guard".into(),
            "enemies".into(),
            creature(),
            &Mapping::new(),
            true,
        )
        .unwrap();
        let mut run =
            Run::new(encounter, "Arena".into(), vec![participant], String::new()).unwrap();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        run.autosave();
        let path = run.storage.as_ref().unwrap().path.to_path_buf();
        assert_eq!(Run::open(&path, campaign).unwrap().source, encounter);
    }

    fn mixed_group() -> Arc<RunGroup> {
        group_of(
            "Mixed",
            "enemies",
            vec![
                (creature(), 1, Overrides::default()),
                (beast(), 2, Overrides::default()),
            ],
        )
    }
    /// F1 in Arrivals: what a group makes the fight. A member that joins on the party's side is an
    /// ally and adds no XP, and a character's level is the saved sheet's now, not the copy the
    /// run kept when it started.
    #[test]
    fn arrivals_weigh_each_member_on_its_side_against_the_saved_levels() {
        let with = |field: &str, value: &str| {
            let mut entry = creature();
            entry.id = Uuid::new_v4();
            entry
                .fields
                .insert(field.into(), serde_yaml_ng::from_str(value).unwrap());
            entry
        };
        let (cr1, cr5) = (
            with("splat_creature", "{type: humanoid, cr_text: '1'}"),
            with("splat_creature", "{type: humanoid, cr_text: '5'}"),
        );
        // Five characters whose run copies say level 3; their saved sheets now say level 4.
        let heroes: Vec<_> = (0..5)
            .map(|_| with("splat_character", "{level: 3}"))
            .collect();
        let participants = heroes
            .iter()
            .map(|entry| ("party", entry))
            .chain(std::iter::repeat_n(("enemies", &cr1), 3))
            .enumerate()
            .map(|(at, (side, entry))| {
                Participant::new(
                    format!("slot{at}"),
                    side.into(),
                    entry.clone(),
                    &Mapping::new(),
                    true,
                )
                .unwrap()
            })
            .collect();
        let mut run =
            Run::new(Uuid::new_v4(), "Ambush".into(), participants, String::new()).unwrap();
        let ally = Overrides {
            side: Some("party".into()),
            ..Overrides::default()
        };
        let mut group = group_of(
            "Mixed",
            "enemies",
            vec![
                (cr1.clone(), 1, Overrides::default()),
                (cr5.clone(), 1, ally),
            ],
        );
        // The group's own total, as the loader sums it, holds both members.
        Arc::get_mut(&mut group).unwrap().xp = 2000;
        run.set_groups(Arc::new(vec![group.clone()]));
        let groups = Arc::new(vec![group.clone()]);
        let scale = |level| {
            Arc::new(crate::difficulty::Scale {
                budgets: Some(crate::difficulty::builtin_budgets()),
                party: heroes.iter().map(|hero| (hero.id, Some(level))).collect(),
                stated: None,
            })
        };
        let snapshot = Uuid::new_v4();
        let level_four = scale(4);
        run.set_reads(snapshot, &groups, &level_four);
        // Counting the CR 5 ally would make the fight Above High. Using the old level-3
        // copies would make it Moderate.
        let rating = |run: &mut Run| {
            let (fight, added) = &run.arrival_words().unwrap()[&group.id];
            (fight.rating.clone().unwrap(), *added)
        };
        let (rated, added) = rating(&mut run);
        assert_eq!(
            (rated.word, rated.xp, rated.budgets[0], added),
            (crate::difficulty::Word::Low, 800, 1250, 200)
        );

        let work = run.arrival_counts.1;
        run.set_reads(snapshot, &groups, &level_four);
        assert_eq!(rating(&mut run).0, rated);
        assert_eq!(
            run.arrival_counts.1, work,
            "an unchanged snapshot reuses its result"
        );
        run.set_reads(Uuid::new_v4(), &groups, &scale(1));
        assert_eq!(
            rating(&mut run).0.budgets[0],
            250,
            "a new revision uses the latest levels"
        );
        run.set_reads(Uuid::new_v4(), &groups, &level_four);

        for (absent, characters, xp) in [(0, 4, 800), (5, 4, 600)] {
            run.fixture_row(absent).present = false;
            run.count_step();
            let rated = rating(&mut run).0;
            assert_eq!(
                (rated.characters, rated.budgets, rated.xp),
                (characters, [1000, 1500, 2000], xp)
            );
        }
        for p in &mut run.fixture_state().participants[..5] {
            p.present = false;
        }
        run.count_step();
        assert!(
            !run.arrival_words().unwrap().contains_key(&group.id),
            "no character is present"
        );
        for p in &mut run.fixture_state().participants {
            p.present = true;
        }
        run.count_step();
        assert_eq!(rating(&mut run).0.xp, 800);
        // Point 1 of the third review: a group that is no longer offered here (it now belongs
        // to another encounter) drops its kept Arrivals line; an offered one keeps it.
        let mut elsewhere = (*group_of("Elsewhere", "enemies", Vec::new())).clone();
        elsewhere.encounter = Some(Uuid::new_v4());
        let elsewhere = Arc::new(elsewhere);
        run.set_groups(Arc::new(vec![group.clone(), elsewhere.clone()]));
        run.arrival_lines.seed(group.id);
        run.arrival_lines.seed(elsewhere.id);
        run.keep_offered_lines();
        assert!(
            run.arrival_lines.holds(&group.id) && !run.arrival_lines.holds(&elsewhere.id),
            "iter-29-R1 point 1: only offered groups keep their lines"
        );
        run.set_groups(Arc::new(vec![group.clone()]));
        // Arrivals' rows show each group once: a second pick of a shown group only moves the
        // keyboard to its row, and a chosen group that comes into the plan shows there only.
        let rows = |run: &Run| {
            run.arrival_offer
                .items()
                .iter()
                .map(|item| match item {
                    ArrivalItem::Heading(title, count) => format!("{title} {count}"),
                    ArrivalItem::Group(group) => group.name.clone(),
                })
                .collect::<Vec<_>>()
        };
        run.keep_arrival_offer();
        assert!(
            rows(&run).is_empty(),
            "a group for any encounter is found, not listed"
        );
        run.pick_group(group.id);
        run.page.focus = None;
        run.pick_group(group.id);
        let name = group.name.clone();
        assert_eq!(rows(&run), ["From group search 1".to_owned(), name.clone()]);
        assert_eq!(
            run.page.focus,
            Some(FocusTarget::Arrival(ad_hoc::ArrivalFocus::Group(group.id))),
            "a second pick moves the keyboard"
        );
        run.planned = PlannedGroups::new(Arc::new([group.id].into()));
        run.keep_arrival_offer();
        assert_eq!(rows(&run), ["In tonight’s plan 1".to_owned(), name.clone()]);
        assert_eq!(run.arrival_offer.picks().count(), 0);
        run.planned = Default::default();
        run.keep_arrival_offer();
        assert!(
            rows(&run).is_empty(),
            "a group out of the plan again is found, not listed"
        );
        // R1, FJ3 (iter-29 G121): a group of allies only still says the fight after it joins:
        // the fight as it is, since an ally that is not a character adds no XP.
        let allies = group_of(
            "Watch Detail",
            "party",
            vec![(cr1.clone(), 1, Overrides::default())],
        );
        run.set_groups(Arc::new(vec![group.clone(), allies.clone()]));
        let rated = run.arrival_words().unwrap()[&allies.id]
            .0
            .rating
            .as_ref()
            .unwrap();
        assert_eq!((rated.word, rated.xp), (crate::difficulty::Word::Low, 600));
        // A neutral group's own XP is unchanged. Its member on another side
        // adds XP. Preview, arrival, a reopened fight and Undo use the same roles.
        let mut watch = group_of(
            "Watch",
            "watch",
            vec![
                (cr5.clone(), 1, Overrides::default()),
                (cr1.clone(), 1, changed("{side: rivals}")),
            ],
        );
        Arc::make_mut(&mut watch).sides.set("watch", false);
        run.set_groups(Arc::new(vec![watch.clone(), allies.clone()]));
        let preview = |run: &mut Run, group: &RunGroup| {
            let (fight, adds) = &run.arrival_words().unwrap()[&group.id];
            (fight.xp, *adds)
        };
        assert_eq!(
            preview(&mut run, &watch),
            (800, 200),
            "only the rival adds XP"
        );
        run.play(Command::AddGroup(watch.clone(), Some(14)));
        assert_eq!(
            preview(&mut run, &allies),
            (800, 0),
            "the watch remains neutral"
        );
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        run.play(Command::AddGroup(allies.clone(), Some(12)));
        let mut reopened = close_and_reopen(&mut run, campaign);
        // Even a later edit to the reusable group cannot change the run's sides.
        Arc::make_mut(&mut watch).sides.set("watch", true);
        Arc::make_mut(&mut watch).sides.set("rivals", false);
        let edited = Arc::new(vec![watch.clone()]);
        reopened.set_reads(Uuid::new_v4(), &edited, &level_four);
        assert_eq!(
            preview(&mut reopened, &watch),
            (1000, 200),
            "the saved run keeps both sides"
        );
        run.set_reads(Uuid::new_v4(), &edited, &level_four);
        run.undo();
        assert_eq!(
            preview(&mut run, &watch),
            (1000, 200),
            "Undo of the allies keeps the watch neutral"
        );
        run.undo();
        assert!(
            run.state().sides.is_empty(),
            "Undo removes the joining sides"
        );
        assert_eq!(
            preview(&mut run, &watch),
            (2400, 1800),
            "Undo lets the edited group bring its own choices"
        );
        run.set_groups(Arc::new(vec![group.clone(), allies.clone()]));
        // FK3, SK3 (iter-29 G129): after a made-up creature joins, its XP is not known; every
        // joining group keeps its fight, with no word and whose XP it is.
        let made_up = with("splat_creature", "{type: undead}");
        run.fixture_state().participants.push(
            Participant::new(
                "Ghost of the Mill".into(),
                "enemies".into(),
                made_up,
                &Mapping::new(),
                true,
            )
            .unwrap(),
        );
        let missing = |run: &mut Run, id| {
            run.count_step();
            let (fight, _) = &run.arrival_words().unwrap()[&id];
            (
                fight.rating.is_some(),
                fight.missing.as_ref().and_then(|missing| missing.words()),
            )
        };
        let ghost = run.state().participants.last().unwrap().name.clone();
        for id in [group.id, allies.id] {
            assert_eq!(
                missing(&mut run, id),
                (false, Some(format!("XP not known: {ghost}")))
            );
        }
        run.fixture_state().participants.pop();
        // A saved sheet that is gone or cannot be read after the run started: the run's old
        // copy never gives the level, so the word does not show; the line names whose level.
        let hero = format!("Level not known: {}", run.row(0).name);
        for saved_level in [None, Some(None)] {
            let mut scale = (*level_four).clone();
            scale.party.remove(&heroes[0].id);
            if let Some(level) = saved_level {
                scale.party.insert(heroes[0].id, level);
            }
            run.set_scale(Arc::new(scale));
            assert_eq!(
                missing(&mut run, group.id),
                (false, Some(hero.clone())),
                "{saved_level:?}"
            );
        }
    }
    #[test]
    fn identical_rolls_once_for_a_mixed_group_with_the_first_members_bonus() {
        let mut run = run();
        run.initiative.grouping = Grouping::Identical;
        // Only one die: a second roll would fail.
        run.fixture_state().random = Random::controlled([10]);
        run.play(Command::AddGroup(mixed_group(), None));
        for p in &run.state().participants[3..] {
            assert_eq!(p.initiative, Some(12), "{}", p.name);
        }
        // A creature's choice covers the rows of that creature (its stat block), whatever
        // arrival brought them, each by its own stat block: a Beast's choice reaches the
        // Beasts of a second arrival, and the Guard that arrived with it keeps its values.
        let mut run = super::tests::run();
        let beast = beast();
        let mixed = || {
            group_of(
                "Mixed",
                "enemies",
                vec![
                    (creature(), 1, Overrides::default()),
                    (beast.clone(), 2, Overrides::default()),
                ],
            )
        };
        run.play(Command::AddGroup(mixed(), Some(5)));
        run.play(Command::AddGroup(mixed(), Some(6)));
        // Rows 3 and 6 are Guards; 4, 5, 7 and 8 are Beasts.
        for (row, hp) in [(3, 5), (4, 10), (8, 11)] {
            let max = run.row(row).max_hp;
            run.play(Command::Health(row, Some(hp), max));
        }
        run.play(Command::InitiativeBy(4, start::InitiativeBy::Score));
        run.play(Command::HpBy(4, start::HpBy::Average));
        let rows: Vec<_> = run
            .state()
            .participants
            .iter()
            .map(|p| (p.name.clone(), p.initiative, p.hp(), p.max_hp))
            .collect();
        for at in [4, 5, 7, 8] {
            assert_eq!(
                (rows[at].1, rows[at].2, rows[at].3),
                (Some(9), Some(40), Some(40)),
                "{} takes its own score and average, in either arrival",
                rows[at].0
            );
        }
        assert_eq!(
            (rows[3].1, rows[3].2, rows[6].1),
            (Some(5), Some(5), Some(6)),
            "the Guards keep their values"
        );
    }
    #[test]
    fn identical_keeps_a_group_as_one_roll_when_npcs_are_rolled_later() {
        let mut run = run();
        run.play(Command::AddGroup(mixed_group(), Some(1)));
        run.play(Command::AddGroup(mixed_group(), Some(2)));
        // One for the three Guards of the roster, then one for each addition.
        run.fixture_state().random = Random::controlled([5, 8, 11]);
        run.play(Command::RollNpcs(Grouping::Identical));
        let totals: Vec<_> = run
            .state()
            .participants
            .iter()
            .map(|p| p.initiative.unwrap())
            .collect();
        assert_eq!(&totals[..3], [7, 7, 7], "the roster's identical Guards");
        assert_eq!(
            &totals[3..6],
            [10, 10, 10],
            "the first addition, not with its like"
        );
        assert_eq!(
            &totals[6..9],
            [13, 13, 13],
            "the second addition, apart from the first"
        );
    }
    #[test]
    fn individual_rolls_each_member_alone_and_a_typed_total_still_applies_to_all() {
        let mut run = run();
        run.initiative.grouping = Grouping::Individual;
        run.fixture_state().random = Random::controlled([10, 6, 15]);
        run.play(Command::AddGroup(mixed_group(), None));
        let totals: Vec<_> = run.state().participants[3..]
            .iter()
            .map(|p| p.initiative)
            .collect();
        assert_eq!(totals, vec![Some(12), Some(5), Some(14)]);
        // M-R0.3: a bonus is signed as everywhere a bonus shows (`design::signed`): `+2`, and a
        // minus sign, never a hyphen, before 1.
        let words = run.state().log.last().cloned().unwrap_or_default();
        assert!(
            words.contains("10 +2 = 12")
                && words.contains("6 \u{2212}1 = 5")
                && !words.contains("-1"),
            "m-r0-3-signed: {words}"
        );
        run.play(Command::AddGroup(mixed_group(), Some(9)));
        assert!(
            run.state().participants[6..]
                .iter()
                .all(|p| p.initiative == Some(9))
        );
    }
    #[test]
    fn by_side_joins_the_side_or_rolls_once_for_a_side_with_none() {
        let mut run = run();
        run.initiative.grouping = Grouping::BySide;
        begin(&mut run);
        assert!(run.joins_side("enemies"), "offer the existing side total");
        run.fixture_state().random = Random::controlled([]);
        run.play(Command::AddGroup(mixed_group(), None));
        assert!(
            run.state().participants[3..]
                .iter()
                .all(|p| p.initiative == Some(20)),
            "the first total on its side, with no die"
        );
        run.fixture_state().random = Random::controlled([6]);
        run.play(Command::AddGroup(
            group_of(
                "Split",
                "rivals",
                vec![
                    (creature(), 1, Overrides::default()),
                    (beast(), 1, Overrides::default()),
                    (creature(), 1, changed("{side: enemies}")),
                ],
            ),
            None,
        ));
        let p = &run.state().participants;
        assert_eq!(p[6].initiative, Some(8), "the new side rolled once");
        assert_eq!(p[7].initiative, Some(8));
        assert_eq!(p[8].initiative, Some(20), "this member's own side");
        assert!(run.last_log().contains("Joins enemies at\u{a0}20"));
    }
    #[test]
    fn explicit_makes_each_addition_its_own_initiative_group() {
        let mut run = run();
        run.initiative.grouping = Grouping::Explicit;
        run.fixture_state().random = Random::controlled([10, 3]);
        run.play(Command::AddGroup(mixed_group(), None));
        run.play(Command::AddGroup(mixed_group(), None));
        let group = |i: usize| run.row(i).initiative_group.clone();
        assert!(group(3).is_some());
        assert_eq!(group(3), group(5));
        assert_ne!(group(3), group(6));
        assert_eq!(run.row(5).initiative, Some(12));
        assert_eq!(run.row(6).initiative, Some(5));
        // The later roll keeps them so.
        run.fixture_state().participants[..3]
            .iter_mut()
            .for_each(|p| p.npc = false);
        run.fixture_state().random = Random::controlled([1, 2]);
        run.play(Command::RollNpcs(Grouping::Explicit));
        assert_eq!(run.row(3).initiative, Some(3));
        assert_eq!(run.row(5).initiative, Some(3));
        assert_eq!(run.row(8).initiative, Some(4));
    }
    #[test]
    fn a_typed_total_uses_no_dice_under_any_rule() {
        for grouping in Grouping::ALL {
            let mut run = run();
            run.initiative.grouping = grouping;
            run.fixture_state().random = Random::controlled([]);
            run.play(Command::AddGroup(mixed_group(), Some(17)));
            assert!(
                run.state().participants[3..]
                    .iter()
                    .all(|p| p.initiative == Some(17)),
                "{grouping:?}"
            );
            assert!(run.last_log().contains("entered by the DM"));
        }
    }
    #[test]
    fn a_group_that_cannot_join_leaves_the_run_as_it_was() {
        let check = |run: &mut Run, group: Arc<RunGroup>, total: Option<i64>, words: &str| {
            let before = serde_json::to_value(run.state()).unwrap();
            let step = (run.step_count(), run.undo_label());
            let error = run.apply(Command::AddGroup(group, total)).unwrap_err();
            assert!(error.contains(words), "{error}");
            assert_eq!(
                serde_json::to_value(run.state()).unwrap(),
                before,
                "{words}"
            );
            assert_eq!((run.step_count(), run.undo_label()), step, "{words}");
        };
        let mut run = started();
        let mut stray = (*guard_group("Stray", 1)).clone();
        stray.problem = Some("Member 1: this creature is unavailable.".into());
        check(&mut run, Arc::new(stray), Some(4), "unavailable");
        let mut empty = (*guard_group("Empty", 1)).clone();
        empty.members.clear();
        check(&mut run, Arc::new(empty), Some(4), "no members");
        let unknown = Entry::parse("u.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Unknown\nsplat_creature: {{}}\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap();
        check(
            &mut run,
            group_of(
                "NoHp",
                "enemies",
                vec![(unknown.clone(), 1, Overrides::default())],
            ),
            Some(4),
            "no maximum HP",
        );
        // A max_hp override gives such a creature one. It then has no bonus to roll with.
        let given = group_of(
            "Given",
            "enemies",
            vec![(unknown, 1, changed("{max_hp: {set: 9}}"))],
        );
        check(&mut run, given.clone(), None, "no initiative bonus");
        run.play(Command::AddGroup(given, Some(4)));
        assert_eq!(run.row(3).hp(), Some(9));
        check(
            &mut run,
            group_of(
                "Weak",
                "enemies",
                vec![(creature(), 1, changed("{max_hp: {add: -20}}"))],
            ),
            Some(4),
            "Maximum HP",
        );
        // A saved run holds at most so many, so a run cannot grow past what it can reopen.
        check(&mut run, guard_group("Many", 1997), Some(4), "2000");
        // Linked characters have one sheet each.
        let mut linked = creature();
        linked.fields.insert(
            "splat_external".into(),
            serde_yaml_ng::from_str("{provider: dndbeyond}").unwrap(),
        );
        check(
            &mut run,
            group_of(
                "Linked",
                "party",
                vec![(linked, 1, changed("{conditions: [Prone]}"))],
            ),
            Some(4),
            "D&D Beyond",
        );
        // The first die can be used before the second roll fails. A refused addition keeps both.
        run.initiative.grouping = Grouping::Individual;
        for dice in [vec![], vec![7]] {
            run.fixture_state().random = Random::controlled(dice);
            check(
                &mut run,
                guard_group("No dice", 2),
                None,
                "controlled die face",
            );
        }
        run.play(Command::End("Done".into()));
        check(&mut run, guard_group("Late", 1), Some(4), "ended");
    }
    // ---- Overrides -------------------------------------------------------------------
    fn overridden(text: &str, starting: &str) -> Result<Participant, String> {
        Participant::with_overrides(
            "slot".into(),
            "enemies".into(),
            creature(),
            &serde_yaml_ng::from_str(starting).unwrap(),
            &changed(text),
            true,
        )
    }
    #[test]
    fn no_overrides_behave_and_save_exactly_as_before() {
        let plain = Participant::new(
            "slot".into(),
            "enemies".into(),
            creature(),
            &Mapping::new(),
            true,
        )
        .unwrap();
        assert_eq!(
            (plain.hp(), plain.max_hp, plain.armor_class),
            (Some(17), Some(20), Some(16))
        );
        let saved = serde_json::to_value(&plain).unwrap();
        assert!(saved.get("changes").is_none(), "a save has no new field");
        assert!(saved.get("added_from").is_none());
    }
    #[test]
    fn each_override_reaches_the_participant_and_the_entry_is_not_touched() {
        let p = overridden(
            "{name: Rival, max_hp: {add: 10}, armor_class: {set: 18}, initiative_bonus: {add: 3}, attack_bonus: {add: 1}, damage_bonus: {add: 1}, speed: {set: 40}, side: rivals, conditions: [Prone], note: Sealed}",
            "{}",
        )
        .unwrap();
        assert_eq!(p.name, "Rival");
        assert_eq!(p.definition.name, "Guard", "the entry keeps its own name");
        assert_eq!(p.max_hp, Some(30));
        assert_eq!(p.hp(), Some(30), "a changed maximum starts at that maximum");
        assert_eq!(p.armor_class, Some(18));
        assert_eq!(p.initiative_bonus, Some(5));
        assert_eq!(p.side, "rivals");
        assert_eq!(p.conditions, vec!["Poisoned", "Prone"], "added to its own");
        assert_eq!(p.definition.fields.stat("max_hp"), Some(20));
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(
            changes.base.max_hp,
            Some(20),
            "the card keeps the old value"
        );
        assert_eq!(changes.base.side, "enemies");
        assert_eq!(
            changes.overrides.table_bonuses(&changes.base),
            vec!["Attack +1", "Damage +1", "Speed 40 ft"]
        );
        // What sync compares with is where the participant began.
        assert_eq!(p.started.hp, Some(30));
        assert_eq!(p.started.conditions.len(), 2);
    }
    #[test]
    fn a_slots_starting_hp_stands_only_when_it_fits_the_changed_maximum() {
        let p = overridden("{max_hp: {add: 10}}", "{hp: 12}").unwrap();
        assert_eq!((p.hp(), p.max_hp), (Some(12), Some(30)));
        let error = overridden("{max_hp: {set: 10}}", "{hp: 12}").err().unwrap();
        assert!(error.contains("slot") && error.contains("above"), "{error}");
        // With no change to the maximum, starting HP keeps its old meaning.
        assert_eq!(
            overridden("{armor_class: {set: 3}}", "{}").unwrap().hp(),
            Some(17)
        );
        // A duplicate condition is one condition.
        let p = overridden("{conditions: [poisoned]}", "{}").unwrap();
        assert_eq!(p.conditions, vec!["Poisoned"]);
    }
    #[test]
    fn a_changed_creature_is_no_longer_identical_to_its_like() {
        let entry = creature();
        let mut members: Vec<_> = (0..3)
            .map(|i| {
                Participant::new(
                    format!("s{i}"),
                    "enemies".into(),
                    entry.clone(),
                    &Mapping::new(),
                    true,
                )
                .unwrap()
            })
            .collect();
        members[0] = Participant::with_overrides(
            "s0".into(),
            "enemies".into(),
            entry,
            &Mapping::new(),
            &changed("{attack_bonus: {add: 1}}"),
            true,
        )
        .unwrap();
        let mut run = Run::new(Uuid::new_v4(), "Arena".into(), members, String::new()).unwrap();
        run.fixture_state().random = Random::controlled([3, 9]);
        run.play(Command::RollNpcs(Grouping::Identical));
        let totals: Vec<_> = run
            .state()
            .participants
            .iter()
            .map(|p| p.initiative)
            .collect();
        assert_eq!(totals, vec![Some(5), Some(11), Some(11)]);
    }
    #[test]
    fn a_saved_run_keeps_a_roster_slots_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let p = overridden(
            "{max_hp: {add: 10}, damage_bonus: {add: 2}, side: rivals}",
            "{}",
        )
        .unwrap();
        let mut run = Run::new(Uuid::new_v4(), "Arena".into(), vec![p], String::new()).unwrap();
        run.play(Command::Initiative(0, Some(9)));
        run.play(Command::Begin);
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        let p = reopened.row(0);
        assert_eq!(p.max_hp, Some(30));
        assert_eq!(p.side, "rivals");
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(changes.overrides.damage_bonus, Some(2));
        assert_eq!(changes.base.max_hp, Some(20));
    }
    #[test]
    fn a_changed_arrival_keeps_its_changes_through_setup_and_combat() {
        let mut run = run();
        run.play(Command::AddGroup(
            group_of(
                "Rivals",
                "rivals",
                vec![(
                    creature(),
                    1,
                    changed(
                        "{name: Captain, attack_bonus: {add: 1}, speed: {set: 40}, note: Sealed}",
                    ),
                )],
            ),
            Some(30),
        ));
        for i in 0..3 {
            run.play(Command::Initiative(i, Some(5)));
        }
        run.play(Command::Begin);
        // Its row says `Changed` and the bonus (`roster::parts`).
        let p = run.row(3);
        let changes = p.changes.as_ref().filter(|_| p.stat_changes()).unwrap();
        let bonuses = changes.overrides.table_bonuses(&changes.base);
        assert!(bonuses.iter().any(|b| b == "Attack +1"), "{bonuses:?}");
    }
    #[test]
    fn iter_1_b_saved_times_use_age_for_recent_calendar_days() {
        let now = 10 * 86_400 + 3_600;
        let words = |at| saved_time(at, now).0;
        assert_eq!(words(now), "just now");
        assert_eq!(words(now - 120), "2 min ago");
        assert_eq!(words(now - 7_200), "2 h ago");
        assert_eq!(words(now - 86_400), "1 day ago");
        assert_eq!(words(now - 90_001), calendar_date(now - 90_001));
        assert_eq!(words(now - 3 * 86_400), calendar_date(now - 3 * 86_400));
        // Issue #1048: the ledger keeps the words until the time `saved_time` gives with them,
        // so they are the same until then and change there; a date gives none. The kept words
        // hold only from the clock they were made at: a clock set back makes them again.
        for at in [now, now - 86_400 + 17] {
            for now in (at.saturating_sub(30)..at + 4 * 86_400).step_by(13) {
                let (words, until) = saved_time(at, now);
                let clock = WordsClock::new(now, until);
                assert_eq!(clock.at(now), now);
                assert_eq!(clock.at(now - 1), now - 1, "a clock set back: {at} {now}");
                match until {
                    None => {
                        assert_eq!(words, calendar_date(at), "only a date never changes");
                        assert_eq!(saved_time(at, now + 30 * 86_400).0, words, "{at} {now}");
                        assert_eq!(clock.at(now + 30 * 86_400), now);
                    }
                    Some(until) => {
                        assert_ne!(words, calendar_date(at), "a date gives no time: {at} {now}");
                        assert!(until > now, "{at} {now}");
                        assert_eq!(saved_time(at, until - 1).0, words, "{at} {now}");
                        assert_eq!(clock.at(until - 1), now);
                        assert_ne!(saved_time(at, until).0, words, "{at} {now}");
                        assert_eq!(clock.at(until), until);
                    }
                }
            }
        }
    }

    #[test]
    fn iter_1_b_invalid_arrival_totals_keep_text_and_run_unchanged() {
        for text in ["-", "--2", "1.5"] {
            let mut run = started();
            let wave = guard_group("Wave", 1);
            let id = wave.id;
            run.set_groups(Arc::new(vec![wave]));
            run.group_totals.insert(id, text.into());
            let count = run.participant_count();
            let history = run.step_count();
            run.add_group_from_panel(id);
            assert_eq!(run.participant_count(), count, "{text}");
            assert_eq!(run.step_count(), history);
            assert_eq!(run.group_totals.get(&id).unwrap(), text);
            assert_eq!(
                run.error.as_deref(),
                Some("Enter a whole number, or clear the field to roll.")
            );
            run.ad_hoc = form("Ghost", "9");
            run.ad_hoc.total = text.into();
            run.add_creature_from_form();
            assert_eq!(run.participant_count(), count, "{text}");
            assert_eq!(run.step_count(), history);
            assert_eq!(run.ad_hoc.total, text);
            assert!(run.creature_add().blocked().is_some());
            run.ad_hoc.total = "−3".into();
            run.add_creature_from_form();
            assert!(run.ad_hoc.total.is_empty(), "the creature total is spent");
            assert_eq!(run.row(count).initiative, Some(-3));
        }
    }

    #[test]
    fn setup_commands_finish_their_fields() {
        let mut run = run();
        assert_eq!(
            run.conc_save_bonus(0),
            None,
            "no bonus without Constitution"
        );
        let key = run.row(0).key.clone();
        run.heal_fields.insert(key.clone(), "2".into());
        run.heal_in_setup(&key);
        assert!(
            !run.heal_fields.contains_key(&key),
            "the heal amount is spent"
        );
        run.tag_fields.insert(key.clone(), "Red".into());
        run.set_tag(&key);
        assert!(!run.tag_fields.contains_key(&key), "the tag is spent");
        run.fixture_row(1).npc = false;
        run.roll_npcs(Grouping::Identical);
        assert!(
            run.page.wants_row(&run.row(1).key, RowFocus::SetupTotal),
            "focus the unrolled player"
        );

        run.page.focus = None;
        run.page.beside(true, false, false);
        let long = "x".repeat(start::TAG_LIMIT + 1);
        run.tag_fields.insert(key.clone(), long.clone());
        run.set_tag(&key);
        assert_eq!(
            (run.tag_fields.get(&key), run.page.focus),
            (Some(&long), None),
            "refused tag keeps words and focus"
        );
    }

    #[test]
    fn a_drop_uses_the_total_typed_beside_the_group_and_a_failure_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = started_run_in(dir.path(), campaign);
        // The first frame consumed the setup request before the DM typed.
        run.page.focus = None;
        run.page.beside(true, false, false);
        let wave = guard_group("Wave", 1);
        let id = wave.id;
        run.set_groups(Arc::new(vec![wave]));
        run.group_totals.insert(id, "13".into());
        let path = run.path().unwrap().to_path_buf();
        let before = fs::read(&path).unwrap();
        let steps = run.step_count();
        run.play(Command::Damage(0, 1));
        let ordinary = fs::read(&path).unwrap() == before && run.needs_save();
        fs::write(&path, b"outside").unwrap();
        let retained = |run: &Run| {
            run.participant_count() == 3
                && run.step_count() == steps + 1
                && run.group_totals.get(&id).is_some_and(|text| text == "13")
                && run.page.focus.is_none()
                && run.has_disk_conflict()
        };
        run.add_group_from_panel(id);
        let refused = retained(&run) && run.needs_save() && fs::read(&path).unwrap() == b"outside";
        fs::write(&path, &before).unwrap();
        run.fixture_writes().extend([
            None,
            Some(splat_campaign::file_batch::Written::Refused(
                splat_campaign::file_batch::Refusal::Changed,
            )),
        ]);
        run.add_group_from_panel(id);
        let pending = fs::read(&path).unwrap();
        let saved = retained(&run) && run.is_held_in(&pending);
        run.add_group_from_panel(id);
        let added = fs::read(&path).unwrap();
        let published = saved_on_disk(&run)
            && run.plan_join_result().is_none()
            && Run::open(&path, campaign)
                .unwrap()
                .state()
                .participants
                .get(3)
                .is_some_and(|row| row.initiative == Some(13));
        run.undo();
        let undone = fs::read(&path).unwrap() == pending;
        run.redo();
        assert_eq!(
            [
                ordinary,
                refused,
                saved,
                published,
                undone,
                fs::read(&path).unwrap() == added
            ],
            [true; 6],
            "panel poll, pre-save refusal, second refusal, immediate reopen, Undo and Redo"
        );
        assert!(
            run.page.focus == Some(FocusTarget::Side),
            "return focus after the add"
        );
        assert_eq!(run.row(3).initiative, Some(13));
        assert!(!run.group_totals.contains_key(&id), "used once");
        run.add_group_from_panel(Uuid::new_v4());
        assert_eq!(
            run.participant_count(),
            4,
            "a group no longer there adds nothing"
        );
        run.fixture_state().random = Random::controlled([7]);
        let baseline = fs::read(&path).unwrap();
        fs::write(&path, b"outside").unwrap();
        run.add_group_from_panel(id);
        let held = run.has_disk_conflict() && run.participant_count() == 4 && run.error.is_none();
        fs::write(&path, baseline).unwrap();
        run.add_group_from_panel(id);
        assert_eq!(
            (
                held,
                run.state().participants.get(4).and_then(|p| p.initiative)
            ),
            (true, Some(9)),
            "one conflict message and the same roll for the next wave"
        );
        run.fixture_state().random = Random::controlled([]);
        run.add_group_from_panel(id);
        assert!(run.error.is_some());

        let many = guard_group("Many", MAX_PARTICIPANTS as u64);
        let id = many.id;
        run.set_groups(Arc::new(vec![many]));
        run.page.focus = None;
        run.group_totals.insert(id, "4".into());
        run.add_group_from_panel(id);
        let total = run.group_totals.get(&id).map(String::as_str);
        assert_eq!(
            (total, run.page.focus),
            (Some("4"), None),
            "refused group keeps total and focus"
        );
    }
}
