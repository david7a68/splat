//! A fight: its participants and turn, its file, its Undo, and what the DM typed for it.
use crate::design::{HasUndo, ResultOrder, acts::Redo, or_unknown as display};
use crate::state_context::StateContext;
#[path = "encounter_run/ad_hoc.rs"]
pub mod ad_hoc;
#[path = "encounter_run/attack.rs"]
pub mod attack;
#[path = "encounter_run/dock.rs"]
pub mod dock;
#[path = "encounter_run/drafts.rs"]
mod drafts;
pub use drafts::FightDraft;
#[path = "encounter_run/dying.rs"]
pub mod dying;
pub use splat_combat::encounter_run::effect;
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
#[path = "encounter_run/step.rs"]
mod step;
#[path = "encounter_run/sync.rs"]
mod sync;
#[path = "encounter_run/view.rs"]
pub mod view;
use crate::design::memo::{Revised, Revision};
use crate::encounter_settings::{Grouping, GroupingWords, Initiative};
pub(crate) use command::keyed;
pub use command::{Command, TableStep, mode_label};
use command::{Joins, roll_block_first};
use save::{Fault, Storage};
pub(crate) use splat_combat::encounter_run::CarryHp;
#[cfg(test)]
use splat_combat::encounter_run::Changes;
pub use splat_combat::encounter_run::FightSummary;
pub use splat_combat::encounter_run::{
    AddedFrom, Carry, FightRow, MAX_PARTICIPANTS, Participant, Phase, PlanPlace,
};
use splat_combat::encounter_run::{Mark, Recovery, SheetShadow, read_saved_bytes};
pub use splat_combat::encounter_run::{is_player, party_member};
use step::Step;
type RunStep = crate::design::acts::Step<Step>;
pub use sync::PartySync;
use sync::{apply_sheet_values, recognized_condition, remote_identity};

#[derive(Default)]
enum RunPlan {
    #[default]
    None,
    Chosen(PlanPlace),
    AtBegin(PlanPlace),
}

impl RunPlan {
    fn at(&self, phase: &Phase) -> Option<PlanPlace> {
        match self {
            Self::None => None,
            Self::AtBegin(_) if *phase == Phase::Setup => None,
            Self::Chosen(place) | Self::AtBegin(place) => Some(place.clone()),
        }
    }
}

const UNDO_LIMIT: usize = 100;
/// The page of an arrival's result that has the fight's own Undo beside it.
pub const ON_RUN: &str = "run";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnreadKind {
    File,
    Foreign,
    Link,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadRunFile {
    pub path: Arc<Path>,
    pub name: Arc<str>,
    pub words: Arc<str>,
    pub detail: Arc<str>,
    pub(crate) kind: UnreadKind,
}

impl UnreadRunFile {
    fn new(path: &Path, entry: RunFile, detail: &str) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name: Arc<str> = name.to_string_lossy().into();
        let kind = match entry {
            RunFile::Link => UnreadKind::Link,
            RunFile::Other => UnreadKind::Other,
            RunFile::Regular
                if fs::read_to_string(path)
                    .is_ok_and(|text| SavedRun::reopen(text.as_bytes(), None).is_ok()) =>
            {
                UnreadKind::Foreign
            }
            RunFile::Regular => UnreadKind::File,
        };
        let words = match kind {
            UnreadKind::Link => format!("{name} is a symbolic link. Splat skips it."),
            _ => format!(
                "Splat cannot read {name} in the run folder. It can hold an unfinished fight."
            ),
        };
        Self {
            path: path.into(),
            name,
            words: words.into(),
            detail: detail.into(),
            kind,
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
use crate::timeline::RunAct;
pub use ad_hoc::RunCreature;
pub use effect::Condition;
pub(crate) use index::RunIndex;
use serde_yaml_ng::{Mapping, Value};
use splat::content::inspiration::Inspiration;
#[cfg(test)]
use splat::content::overrides::{Base, Overrides};
use splat::{content::Entry, dice::Random};
use splat_party::party::calendar_time;
pub use splat_session_records::encounter_run::{
    DeletedRun, RunFolderFault, RunTarget, SETUP_HEADING, SavedRunInfo, Standing, check_run,
};
use splat_session_records::encounter_run::{RunFile, prep_parts, state_words};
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

#[derive(Default)]
enum Dialog {
    #[default]
    None,
    Close,
    End,
    DropAmounts(Vec<dock::Number>),
    Stop(Vec<String>),
}

impl Run {
    fn open_dialog(&mut self, dialog: Dialog) {
        self.dialog = dialog;
        self.page.focus = self.ending().then_some(FocusTarget::Outcome);
    }

    pub fn ask_end(&mut self) {
        self.leave_amount();
        self.open_dialog(Dialog::End);
    }

    fn can_edit_outcome(&self) -> bool {
        self.state.phase == Phase::Running
    }

    pub fn confirm_end(&mut self) {
        if self.ending() && self.can_edit_outcome() {
            self.dismiss_dialog();
            let outcome = self.outcome.as_str().trim().to_owned();
            if self.try_command(Command::End(outcome))
                && let Phase::Ended { outcome } = &self.state.phase
            {
                // Only submission accepts the trimmed words. Recovery compares exact text.
                self.outcome = outcome.as_str().into();
            }
        }
    }

    pub fn ask_close(&mut self) {
        self.open_dialog(Dialog::Close);
    }

    pub fn dismiss_dialog(&mut self) {
        self.dialog = Dialog::None;
        self.page.give_keyboard_back();
    }

    pub fn closing(&self) -> bool {
        matches!(self.dialog, Dialog::Close)
    }

    pub fn ending(&self) -> bool {
        matches!(self.dialog, Dialog::End)
    }

    pub fn stopping(&self) -> Option<&[String]> {
        match &self.dialog {
            Dialog::Stop(review) => Some(review),
            _ => None,
        }
    }
}

pub use splat_session_records::encounters::PlannedGroups;

pub use splat_content_ui::roster::{FaultKind, GroupMember, MemberFault, RunGroup, grouped_number};
type State = splat_combat::encounter_run::State;
type SavedRun = splat_combat::encounter_run::SavedRun;

type Hp = (Option<i64>, i64);

fn hp_of(p: &Participant) -> Hp {
    (p.hp(), p.temporary_hp)
}

/// A player who gets the HP that Party shows.
struct CarriedRow {
    index: usize,
    /// The HP that the DM can go back to: the sheet's, or the one in the saved setup.
    back: Option<Hp>,
    /// What Party gave last.
    now: Hp,
    mark: Mark,
}

impl CarriedRow {
    fn participant<'a>(
        &self,
        state: &'a State,
        syncs: &BTreeMap<usize, crate::combat_sync::CombatSync>,
    ) -> Option<&'a Participant> {
        let live = syncs.get(&self.index).is_some_and(|sync| sync.enabled);
        (!live && state.has(self.index)).then(|| &state.participants[self.index])
    }
}

/// The HP that the party brings from the session's last fight or rest.
#[derive(Default)]
struct CarriedHp {
    /// The setup came back from its file.
    saved: bool,
    sources: BTreeMap<usize, [String; 2]>,
    rows: Vec<CarriedRow>,
    missing: Vec<String>,
}

impl CarriedHp {
    /// The values that the DM can go back to.
    fn back_word(&self) -> &'static str {
        if self.saved { "saved" } else { "starting" }
    }
}

/// What the DM types for a row, a group or a party member, by its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Total,
    Heal,
    Tag,
    Note,
    Effect,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FocusTarget {
    FirstMissing,
    Begin,
    Roster,
    Amount,
    TypeAmount,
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
    CurrentHp,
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
pub use page::{Keyboard, KeyboardAt, NotesBeside, RunPage};

pub use crate::rolls::RollOwner;

#[derive(Default)]
pub struct Run {
    pub(crate) run_index: RunIndex,
    /// The list's spelling of this fight's folder, only while the two folders match.
    pub(crate) listed_folder: Option<PathBuf>,
    pub(crate) copied: Option<splat_campaign::changes::Seen>,
    draft_editor: splat_content::recovery::Editor,
    draft_owner: Uuid,
    state: State,
    initiative: Initiative,
    storage: Option<Storage>,
    unsaved: bool,
    fault: Option<Fault>,
    steps: Vec<RunStep>,
    committed: rolling::Committed,
    pub added: crate::design::Acts<Run>,
    last_act: RunAct,
    revision: Revised<u64>,
    syncs: BTreeMap<usize, crate::combat_sync::CombatSync>,
    spent_inspiration: BTreeSet<String>,
    read_only_sheets: BTreeSet<(String, String)>,
    sync_shadows: BTreeMap<usize, SheetShadow>,
    /// The rows as Start wrote them. None in a fight that came back from its file.
    prepared: Option<Vec<Participant>>,
    pub page: RunPage,
    pub name: String,
    pub id: Uuid,
    pub source: Uuid,
    plan: RunPlan,
    pub roster_source: Option<(PathBuf, String)>,
    roster_stamp: Option<(Option<std::time::SystemTime>, u64)>,
    pub roster_faults: Vec<crate::encounters::RosterFault>,
    roster_names: BTreeMap<String, String>,
    dock: rolling::Dock,
    /// The action that waits for the review of a sheet.
    waiting: Option<rolling::Cast>,
    dying: Option<dying::Roll>,
    /// What the last Undo put in Amount, until the DM goes on.
    returned: Option<dock::Applied>,
    pub inspiration: Option<Inspiration>,
    sheet_inspiration: BTreeMap<usize, bool>,
    pub recovery: Recovery,
    portraits: BTreeMap<String, Option<PathBuf>>,
    portraits_read: Option<Instant>,
    pub arrival_offer: arrivals::ArrivalOffer,
    reads_from: Option<Revision>,
    carried: CarriedHp,
    /// The last roll with no target: of the row with this key, or of the dice field.
    standalone: Option<(Option<String>, crate::rolls::Rolled)>,
    /// The last roll, when its d20 shows a 20 or a 1, and if the verdict of an attack says it.
    natural: Option<(crate::rolls::Natural, bool)>,
    typed: BTreeMap<(String, Field), String>,
    /// Each number that is not applied: the one in Amount and those that wait.
    numbers: Vec<dock::Number>,
    /// The corrected share returned to its row, until dismissal or the next fight step.
    reviewed_save: Option<(u64, usize)>,
    next_number: u64,
    pub dice: String,
    pub dice_error: Option<String>,
    /// Successful uses of the free dice since opening this fight.
    pub dice_rolls: usize,
    pub outcome: drafts::OutcomeInput,
    pub error: Option<String>,
    pub setup_details: String,
    dialog: Dialog,
    pub keep_party_synced: bool,
    pub connected: bool,
    pub simulate_connection: bool,
    pub notice: Option<String>,
    /// Rows that kept temporary HP higher than this amount, until the next act.
    kept_temp: Option<(Vec<usize>, i64)>,
    pub recording_notice: Option<&'static str>,
    pub copy_label: Option<String>,
    pub account_status: Option<crate::design::Status<'static>>,
    pub continue_blocked: Option<&'static str>,
    /// Recovery advice from the matching folder, rebuilt when the list or fight changes.
    pub(crate) listed_copies: Option<String>,
    /// The last refused Continue on this fight, until a new step, file check or dismissal.
    pub(crate) continue_refusal: Option<notes::ContinueRefusal>,
    pub content: Option<Arc<crate::lookup::ContentIndex>>,
    pub sheet: Option<Arc<splat::character::EntitySnapshot>>,
    pub sheet_for: Option<usize>,
    pub for_note: Option<String>,
    pub copy_failure: Option<String>,
    pub groups: Option<Arc<Vec<Arc<RunGroup>>>>,
    pub scale: Option<Arc<crate::difficulty::Scale>>,
    pub creatures: Arc<ad_hoc::RunCreatures>,
    pub planned: PlannedGroups,
    pub ad_hoc: ad_hoc::AdHoc,
    pub party: Option<Arc<Vec<Arc<RunCreature>>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
const SINCE_SAVED: &str = "Party HP changed since this setup was saved.";
const END_STEP: &str = "end fight";
pub const NEXT_STEP: &str = "next turn";
const CONTINUE_STEP: &str = "continue fight";
pub const CLOSE_BLOCKED: &str =
    "Wait for pending sync changes, resolve conflicts, or stop party sync before closing.";
pub const CONTINUE_LATER: &str = "This fight cannot go on: a later fight or rest was played.";
const CONTINUE_NO_EVENT: &str = "This fight cannot go on: it is not on the Timeline.";
const CONTINUE_NEEDS_TIMELINE: &str =
    "Splat cannot read Timeline.md. Fix it on the Timeline page to continue this fight.";
pub const CONTINUE_DISK_CHANGED: &str =
    "Timeline.md changed on disk. Settle it on the Timeline page to continue this fight.";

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draft {
    Row(String, Panel, Option<RowFocus>),
    /// The recovery key of work that only the read-only review can show.
    Review(String),
    /// A number with no target.
    Amount,
    Creature,
    Outcome,
}

fn draft_row(owner: &str, p: &Participant) -> String {
    format!("{owner}/{}/{}", p.definition.id, p.key)
}

/// The saved note and the words waiting for Add note.
pub type NoteDraft = (String, String);

impl Run {
    pub(crate) fn set_plan(&mut self, place: Option<PlanPlace>) {
        self.plan = place.map_or(RunPlan::None, RunPlan::Chosen);
    }

    /// A choice at Setup outlives Undo of round one. A line assigned by
    /// round one belongs to that step and returns with Redo.
    pub fn begin_on(&mut self, free: Option<PlanPlace>) {
        self.page.show(Panel::Reference);
        if self.try_command(Command::Begin) && !matches!(self.plan, RunPlan::Chosen(_)) {
            self.plan = free.map_or(RunPlan::None, RunPlan::AtBegin);
        }
    }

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

    pub fn roll_owner(&self) -> RollOwner {
        RollOwner(self.id, self.last_act, self.page.selected)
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
        command::number_added(&[], &mut participants);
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

    pub(crate) fn untouched_setup(&self, pending_forms: bool) -> bool {
        let as_prepared = |rows: &Vec<Participant>| {
            let on = |row| self.syncs.get(&row).filter(|sync| sync.ready());
            // A value that waits for its sheet is something that was done.
            let same = |(row, (was, now)): (usize, (&Participant, &Participant))| {
                let mut was = was.clone();
                if let Some((sheet, sync)) = on(row).and_then(|it| Some((it.confirmed()?, it))) {
                    apply_sheet_values(&mut was, sheet, sync.max_hp());
                }
                !was.edited(now)
            };
            rows.len() == self.rows().len()
                && rows.iter().zip(self.rows()).enumerate().all(same)
                && self.state.order.iter().copied().eq(0..rows.len())
        };
        let only_in_log = |step: &RunStep| step.applied() && step.only_in_log();
        !pending_forms
            && self.state.phase == Phase::Setup
            && !self.committed.in_log
            && !self.steps.iter().any(only_in_log)
            && self.prepared.as_ref().is_some_and(as_prepared)
            && self.spent_inspiration.is_empty()
            && !self.has_inputs()
    }

    pub fn typed(&self, key: &str, field: Field) -> Option<&str> {
        self.typed.get(&(key.to_owned(), field)).map(String::as_str)
    }

    pub fn type_in(&mut self, key: &str, field: Field, words: &str) {
        self.forget_refusal(key, field);
        self.typed.insert((key.to_owned(), field), words.to_owned());
    }

    pub fn take_typed(&mut self, key: &str, field: Field) -> Option<String> {
        self.forget_refusal(key, field);
        self.typed.remove(&(key.to_owned(), field))
    }

    fn forget_refusal(&mut self, key: &str, field: Field) {
        if field == Field::Effect {
            self.page
                .effect_refused
                .take_if(|(owner, _)| owner.as_str() == key);
        }
    }

    /// What waits for the DM. After the end no number can be applied; the Undo of the end brings
    /// it back.
    pub fn drafts(&self) -> Vec<(String, Draft)> {
        let mut drafts = Vec::new();
        for (index, p) in self.rows().iter().enumerate() {
            let typed = |field| self.typed(&p.key, field).is_some_and(|it| !it.is_empty());
            let sync = self.syncs.get(&index);
            let rest = sync.is_some_and(|sync| sync.preparing_rest());
            let (note, effect) = (Some(RowFocus::Note), Some(RowFocus::OtherEffect));
            let waits = !self.ended() && !self.waits_for(Some(&p.key)).is_empty();
            for (_, what, panel, field) in [
                (waits, "amount", Panel::Reference, None),
                (typed(Field::Note), "note", Panel::Record, note),
                (typed(Field::Effect), "effect", Panel::Conditions, effect),
                (rest, "rest", Panel::Record, None),
            ]
            .into_iter()
            .filter(|(typed, ..)| *typed)
            {
                let words = format!("{what} for {}", p.shown_name());
                let draft = if self.ended() && field.is_some() {
                    let row = draft_row(&format!("run/{}", self.id), p);
                    Draft::Review(splat_content::recovery::key::run(&row, what))
                } else {
                    Draft::Row(p.key.clone(), panel, field)
                };
                drafts.push((words, draft));
            }
        }
        if !self.ended() && self.untargeted().is_some() {
            drafts.push(("amount with no target".to_owned(), Draft::Amount));
        }
        if self.ad_hoc.has_input() {
            let draft = if self.ended() {
                Draft::Review(self.arrival_key())
            } else {
                Draft::Creature
            };
            drafts.push((self.ad_hoc.draft_label(), draft));
        }
        if self.outcome.draft(&self.state.phase).is_some() {
            let draft = if self.can_edit_outcome() {
                Draft::Outcome
            } else {
                Draft::Review(self.outcome_key())
            };
            drafts.push(("outcome".to_owned(), draft));
        }
        drafts
    }

    pub fn has_inputs(&self) -> bool {
        !self.drafts().is_empty()
    }

    pub fn draft_fields(&self) -> String {
        let fields: Vec<_> = self.drafts().into_iter().map(|(words, _)| words).collect();
        splat_campaign::and_list(&fields)
    }

    pub fn review_draft(&mut self) {
        if let Some((_, draft)) = self.drafts().first() {
            self.review(draft);
        }
    }

    pub fn review(&mut self, draft: &Draft) {
        if self.ended() {
            return;
        }
        self.page.wants_side_closed = true;
        match draft {
            Draft::Amount => self.page.show(Panel::Reference),
            Draft::Creature => self.show_arrivals(),
            Draft::Outcome if self.can_edit_outcome() => self.open_dialog(Dialog::End),
            Draft::Outcome | Draft::Review(_) => {}
            Draft::Row(key, panel, field) => {
                if let Some(index) = self.row_of(key) {
                    self.select(index);
                    self.page.show(*panel);
                    self.page.focus = field.map(|field| FocusTarget::Row(key.clone(), field));
                }
            }
        }
    }

    pub fn remove_untouched_setup(&self, pending_forms: bool) -> Option<String> {
        use splat_campaign::file_batch::{Refusal, remove_untouched_creation};
        if !self.untouched_setup(pending_forms) {
            return None;
        }
        let storage = self.storage.as_ref()?;
        match remove_untouched_creation(&storage.path, storage.seen()?) {
            Ok(()) | Err(Refusal::Changed | Refusal::Exists) => None,
            Err(why) => Some(why.words(&storage.path)),
        }
    }

    pub(super) fn starting_hp(&mut self, rows: Vec<(usize, CarryHp)>, carry: &Carry) {
        let row = |(index, take)| {
            let (p, mut row) = (&self.rows()[index], self.carried_row(index, take));
            // A maximum of the encounter gives the row more HP than its sheet has.
            let sheet = carry.sheet_hp(p.definition.id, p.max_hp).or(p.hp());
            row.back = Some((sheet, p.temporary_hp));
            row
        };
        self.carried.rows = rows.into_iter().map(row).collect();
        let rows = self.carry_hp(carry);
        let line = format!("{}: {}.", self.hp_source(&rows), hp_line(&rows));
        let carried = !rows.is_empty();
        for (row, p) in rows {
            self.state.participants[row] = p;
        }
        self.prepared = Some(self.rows().to_vec());
        if carried {
            self.state.log.push(line.clone());
            self.state.last_change = Some(line);
            self.changed();
        }
    }

    fn carried_row(&self, index: usize, take: CarryHp) -> CarriedRow {
        let p = &self.rows()[index];
        CarriedRow {
            index,
            back: Some(hp_of(p)),
            now: hp_of(p),
            mark: p.mark(take),
        }
    }

    /// Use copies of the setup marks. Cancel must leave every correction in place.
    pub fn setup_difference(&self, choices: &[Carry; 2]) -> Option<[String; 2]> {
        let mut lines = [Vec::new(), Vec::new()];
        for row in &self.carried.rows {
            let Some(p) = row
                .participant(&self.state, &self.syncs)
                .filter(|p| p.present)
            else {
                continue;
            };
            let numbers = choices.each_ref().map(|carry| {
                let mut mark = row.mark;
                p.follow(carry, &mut mark)
                    .map_or_else(|| p.health(), |given| given.shown)
            });
            if numbers[0] != numbers[1] {
                for (lines, [hp, temp]) in lines.iter_mut().zip(numbers) {
                    lines.push(hp_words_for(p, hp, temp.unwrap_or(0)));
                }
            }
        }
        (!lines[0].is_empty()).then(|| lines.map(|lines| splat_campaign::and_list(&lines)))
    }

    /// The players whose HP changes. A live sheet is newer than Party.
    fn carry_hp(&mut self, carry: &Carry) -> Vec<(usize, Participant)> {
        let mut rows = Vec::new();
        let (saved, mut read) = (self.carried.saved, false);
        for row in &mut self.carried.rows {
            let Some(p) = row.participant(&self.state, &self.syncs) else {
                continue;
            };
            let before = row.mark;
            let Some(given) = p.follow(carry, &mut row.mark) else {
                continue;
            };
            if let Some(from) = carry.sources(p.definition.id) {
                let old = self.carried.sources.entry(row.index).or_default();
                for (old, from) in old.iter_mut().zip(from) {
                    if old.as_str() != from {
                        from.clone_into(old);
                    }
                }
            }
            read |= row.mark != before;
            row.now = (given.party[0], given.party[1].unwrap_or(0));
            if given.shown != p.health() {
                let mut p = match row.back.filter(|_| !saved) {
                    Some(sheet) => on_sheet(p, sheet),
                    None => p.clone(),
                };
                p.take_hp(&given);
                rows.push((row.index, p));
            }
        }
        if self.carried.missing != carry.missing() {
            self.carried.missing = carry.missing().to_vec();
        }
        if read {
            self.changed();
        }
        rows
    }

    /// Until the fight starts, the players have the HP that Party shows. A number that the DM sets
    /// here stays until something newer gives HP.
    pub fn follow_party(&mut self, carry: &Carry) {
        if self.state.phase != Phase::Setup {
            return;
        }
        let rows = self.carry_hp(carry);
        if rows.is_empty() {
            return;
        }
        for (row, p) in &rows {
            // It is no act of the DM, so the setup stays untouched.
            let prepared = self.prepared.as_mut().and_then(|rows| rows.get_mut(*row));
            if let Some(prepared) = prepared {
                prepared.set_hp(p.hp());
                prepared.temporary_hp = p.temporary_hp;
            }
        }
        let line = format!("{}: {}.", self.hp_source(&rows), hp_line(&rows));
        self.party_hp("change starting HP".into(), line, rows);
    }

    pub(super) fn party_order(&self) -> u64 {
        let setup = self.state.phase == Phase::Setup;
        let marks = self.marks().filter(|_| setup);
        marks.map(|(_, mark)| mark.order()).max().unwrap_or(0)
    }

    /// Each new party row starts with the HP that Party shows.
    fn member_took_hp(&mut self, index: usize) {
        let row = CarriedRow {
            back: None,
            ..self.carried_row(index, CarryHp::Both)
        };
        self.carried.rows.retain(|old| old.index != row.index);
        self.carried.rows.push(row);
    }

    /// How far this setup has read Party.
    pub fn marks(&self) -> impl Iterator<Item = (usize, &Mark)> {
        let rows = self.carried.rows.iter();
        rows.map(|row| (row.index, &row.mark))
    }

    fn party_hp(&mut self, label: String, line: String, rows: Vec<(usize, Participant)>) {
        if !rows.is_empty()
            && let Err(error) = self.apply(Command::PartyHp(label, line, rows))
        {
            self.error = Some(error);
        }
    }

    /// Compare the setup with the offered values, in either direction. Only the numbers
    /// that differ need a source. A correction can replace just one of the two.
    fn hp_source(&self, rows: &[(usize, Participant)]) -> String {
        let sources = rows
            .iter()
            .filter_map(|(index, other)| {
                let here = &self.rows()[*index];
                let [hp, temp] = self.carried.sources.get(index)?;
                let hp_changed = here.hp() != other.hp();
                let temp_changed = here.temporary_hp != other.temporary_hp;
                let from = if temp_changed && !hp_changed {
                    format!("temporary HP from {temp}")
                } else if temp_changed && hp != temp {
                    format!("HP from {hp}, temporary HP from {temp}")
                } else {
                    format!("HP from {hp}")
                };
                Some((here, from))
            })
            .collect::<Vec<_>>();
        if let Some((_, first)) = sources.first()
            && sources.iter().all(|(_, from)| from == first)
        {
            return format!("Party {first}");
        }
        let words = sources
            .into_iter()
            .map(|(p, from)| format!("{}: {from}", p.shown_name()));
        words.collect::<Vec<_>>().join(" · ")
    }

    fn back_to_sheets(&self) -> Vec<(usize, Participant)> {
        let rows = self.carried.rows.iter().filter_map(|row| {
            let reading = self.syncs.get(&row.index).is_some_and(|sync| sync.ready());
            let back = row.back.filter(|back| row.now != *back)?;
            if reading || !self.state.has(row.index) {
                return None;
            }
            let p = &self.rows()[row.index];
            if hp_of(p) != row.now {
                return None;
            }
            let restored = on_sheet(p, back);
            (hp_of(&restored) != row.now).then_some((row.index, restored))
        });
        rows.collect()
    }

    pub fn prep(&self) -> (&str, Option<&str>) {
        prep_parts(&self.setup_details)
    }

    pub fn current(&self) -> Option<usize> {
        self.state.current()
    }

    pub fn next_up(&self) -> Option<usize> {
        let running = self.state.phase == Phase::Running;
        let next = running.then(|| self.state.turn_after(self.initiative.roster_ties));
        Some(next??.row)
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
            line: result.line.clone(),
        }))?;
        Ok(result)
    }
    pub fn add_group(&mut self, group: Arc<RunGroup>, total: Option<i64>) -> Result<(), String> {
        self.apply(Command::Join(group, total, Joins::Group))
    }

    pub fn join_from_plan(&mut self, group: Arc<RunGroup>) -> Result<(), String> {
        if let Some(why) = group.blocked_for(Some(self.source)) {
            return Err(why.to_owned());
        }
        self.add_group(group, None)?;
        self.say_added("plan");
        Ok(())
    }

    /// The result of the last step, for the page `from` that made it.
    pub fn say_added(&mut self, from: &'static str) {
        let (Some(step), Some(line)) = (self.next_step(false), self.state.log.last().cloned())
        else {
            return;
        };
        let (id, start) = (step.id, step.added().unwrap_or(self.rows().len()));
        let tie = self.arrival_tie(start).map(|(first, before)| {
            let (rows, state) = (self.rows(), &self.state);
            let (arrival, other) = (&rows[first], rows[before].shown_name());
            let tied = (first..rows.len()).filter(command::tied_arrivals(rows, first));
            let group = arrival.added_from.as_ref().map_or("", |from| &from.group);
            let who = match (tied.count(), group) {
                (count, group) if count == rows.len() - start && !group.is_empty() => group.into(),
                (1, _) => arrival.shown_name(),
                (_, "") => "them".into(),
                (count, group) => format!("{count} of {group}"),
            };
            let total = arrival.initiative.unwrap_or_default();
            let mut words = format!("Tied with {other} at {total}, placed after.");
            let acted = state.order[..=state.cursor].contains(&before);
            if acted && state.phase == Phase::Running {
                words.push_str(&format!(" If you move {who}, the turn comes next round."));
            }
            let action = crate::design::acts::NamePair {
                verb: "Move",
                first: who,
                between: "before",
                second: other,
            };
            (first, before, words, action)
        });
        // Travel clears this result. The run keeps the reverse step.
        if from == ON_RUN {
            if let Some((_, _, words, _)) = &tie {
                self.added.ask(from, format!("{line} {words}"));
            } else {
                self.added.say(from, line);
            }
        } else {
            let label = self.undo_label();
            self.added.swap_at(
                id,
                from,
                line,
                label,
                Redo::NoWords,
                move |run: &mut Run| {
                    if run.next_step(false).map(|step| step.id) != Some(id) {
                        return Err("The fight changed after this.".into());
                    }
                    run.travel(id)
                },
            );
            if let Some((_, _, words, _)) = &tie {
                self.added.ask(format!("{from} tie"), words);
                self.added.owned_by(from);
            }
        }
        if let Some((first, before, _, label)) = tie {
            self.added.offer_pair(label, move |run: &mut Run| {
                if run.next_step(false).map(|step| step.id) == Some(id) {
                    run.arrives(from, Command::MoveArrivalBefore(first, before));
                }
            });
        }
    }

    fn arrives(&mut self, from: &'static str, command: Command) -> bool {
        let done = self.try_command(command);
        if done {
            self.say_added(from);
        }
        done
    }

    fn arrival_tie(&self, start: usize) -> Option<(usize, usize)> {
        if self.state.phase == Phase::Setup && self.initiative.roster_ties {
            return None;
        }
        let rows = self.rows();
        let mut arrivals = rows.iter().enumerate().skip(start);
        arrivals.find_map(|(first, arrival)| {
            let total = Some(arrival.initiative?);
            let mut order = self.state.order.iter().copied().rev();
            let tied =
                |i: &usize| *i < start && rows[*i].takes_turns() && rows[*i].initiative == total;
            let before = roll_block_first(&self.state, order.find(tied)?);
            // A row that waits to move has no place yet.
            (self.state.moves_after_turn() != Some(before)).then_some((first, before))
        })
    }

    pub fn unend(&mut self, timeline: &mut crate::timeline::Book) {
        if self.ended() && self.check_continue_timeline(timeline).is_none() {
            self.run_command(Command::Continue);
        }
    }

    pub(crate) fn check_continue_timeline(
        &mut self,
        timeline: &mut crate::timeline::Book,
    ) -> Option<&'static str> {
        self.continue_blocked = if timeline.read_if_changed() {
            continue_blocked(timeline.events(), timeline.unreadable().is_none(), self.id)
        } else {
            Some(CONTINUE_DISK_CHANGED)
        };
        self.continue_blocked
    }

    pub fn log_text(&self) -> String {
        format!("{}\n\n{}", self.name, self.state.log.join("\n"))
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        use splat_content::recovery::key;
        let storage = self.storage.as_ref();
        if storage.is_none_or(|file| Some(file.campaign) != drafts.campaign()) {
            return;
        }
        let owner = format!("run/{}", self.id);
        if self.draft_owner != self.id {
            drafts.move_run(self.draft_owner, self.id);
            self.draft_owner = self.id;
        }
        let held = self.held_drafts();
        for index in 0..self.rows().len() {
            let p = &self.state.participants[index];
            let row = draft_row(&owner, p);
            let field = |field| key::run(&row, field);
            let (claim, saved) = drafts.claim::<NoteDraft>(&self.draft_editor, field("note"));
            if let Some((mut before, words)) = saved {
                command::append_note(&mut before, &words);
                if p.notes != before {
                    let note = (p.key.clone(), Field::Note);
                    self.typed.entry(note).or_insert(words);
                }
            }
            let typed = |field| {
                let words = self.typed.get(&(p.key.clone(), field));
                words.filter(|words| !words.is_empty())
            };
            let note = typed(Field::Note);
            if note.is_some() || !self.unsaved {
                claim.changes(drafts, note.is_some(), || {
                    note.map(|words| (&p.notes, words))
                });
            }
            let (claim, saved) = drafts.claim(&self.draft_editor, field("effect"));
            if let Some(words) = saved.filter(|_| typed(Field::Effect).is_none()) {
                let effect = (p.key.clone(), Field::Effect);
                self.typed.insert(effect, words);
            }
            let words = self.typed.get(&(p.key.clone(), Field::Effect));
            let words = words.filter(|words| !words.is_empty());
            claim.changes(drafts, words.is_some(), || words);
            let (claim, saved) = drafts.claim(&self.draft_editor, field("amount"));
            let key = p.key.clone();
            self.recover_numbers(Some(&key), saved.unwrap_or_default());
            let waits = self.amount_draft(Some(&key), &held);
            claim.changes(drafts, !waits.is_empty(), || waits);
            if let Some(sync) = self.syncs.get_mut(&index) {
                sync.recover_rest(drafts, &row);
            }
        }
        let (claim, saved) = drafts.claim(&self.draft_editor, key::run(&owner, "amount"));
        self.recover_numbers(None, saved.unwrap_or_default());
        let free = self.amount_draft(None, &held);
        claim.changes(drafts, !free.is_empty(), || free);
        self.detach_edited_arrival();
        let arrival = self.arrival_key();
        let saved = !self.unsaved;
        self.ad_hoc
            .recover(drafts, &self.draft_editor, arrival, &self.state, saved);
        self.recover_outcome(drafts);
    }

    pub fn ended(&self) -> bool {
        matches!(self.state.phase, Phase::Ended { .. })
    }

    pub fn side_names(&self) -> Vec<String> {
        let mut sides: Vec<String> = Vec::new();
        for (_, p) in self.state.here() {
            if !sides.contains(&p.side) {
                sides.push(p.side.clone());
            }
        }
        sides
    }

    /// A direct World join used the note ID as its group ID. Other arrivals
    /// used the ID of a saved group or a fresh ID for the form. Only promote
    /// a confirmed World link. A later catalogue can restore a missing note.
    pub(crate) fn link_saved_npcs(&mut self, world: impl Fn(Uuid) -> bool) {
        let mut linked = false;
        for (index, row) in self.state.participants.iter_mut().enumerate() {
            if let Some(from) = &row.added_from
                && row.npc_identity()
                && !row.definition.fields.contains_key("splat_run_npc_id")
                && world(from.group_id)
            {
                crate::world::set_run_npc_id(Arc::make_mut(&mut row.definition), from.group_id);
                linked = true;
                // Undo and Redo can restore an earlier copy of this participant.
                for step in &mut self.steps {
                    if let Some(pair) = step.rows.get_mut(&index) {
                        for saved in pair.iter_mut().flatten() {
                            saved.definition = Arc::clone(&row.definition);
                        }
                    }
                }
            }
        }
        if linked {
            self.changed();
        }
    }

    pub fn arrivals_in_run(&self) -> BTreeMap<Uuid, (usize, Option<i64>)> {
        let mut here = BTreeMap::new();
        for (index, row) in self.state.here() {
            let place = (index, row.initiative);
            if let Some(from) = &row.added_from {
                here.insert(from.group_id, place);
            }
            if let Some(id) = crate::world::run_npc_id(&row.definition) {
                here.insert(id, place);
            }
        }
        here
    }

    pub fn select_arrival(&mut self, index: usize) {
        if index < self.rows().len() {
            if self.state.phase == Phase::Setup {
                self.page.select_setup(index);
            } else {
                self.select(index);
            }
            self.page.show(Panel::Reference);
            self.page.scroll = true;
        }
    }

    fn follow_turn(&mut self) {
        self.leave_amount();
        self.end_waiting();
        if let Some(current) = self.current() {
            self.page.follow_turn(current);
        }
        self.page.scroll = true;
        self.clear_targets();
        self.dock = rolling::Dock::default();
    }

    fn name_of(&self, row: Option<usize>) -> Option<String> {
        Some(self.rows()[row?].shown_name())
    }

    pub fn current_name(&self) -> Option<String> {
        self.name_of(self.current())
    }

    /// Who is next, or why no turn can start.
    pub fn next_words(&self) -> Option<String> {
        let running = self.state.phase == Phase::Running;
        let stops = self.state.no_turns().filter(|_| running);
        let next = || Some(format!("Next: {}", self.name_of(self.next_up())?));
        stops.map(str::to_owned).or_else(next)
    }

    pub fn sync_name(&self, state: crate::combat_sync::SyncState) -> Option<String> {
        self.name_of(self.first_sync_in(state))
    }

    pub fn sync_stopped(&self) -> bool {
        self.syncs.values().any(|sync| sync.session_lost())
    }

    pub fn summary(&self) -> FightSummary {
        self.state.summary(self.id, &self.spent_inspiration)
    }

    pub fn fight_row(&self, p: &Participant) -> FightRow {
        FightRow::of(p, &self.spent_inspiration)
    }

    pub fn party_now(&self) -> BTreeMap<Uuid, FightRow> {
        let players = self.state.here().map(|(_, p)| p).filter(|p| is_player(p));
        players
            .map(|p| (p.definition.id, self.fight_row(p)))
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
            act: self.last_act,
            past_outcomes: self.state.past_outcomes.clone(),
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
                // Storage compares only content. The panel also shows the last read.
                (Some(old), Some(new)) => {
                    old.same_sheet(new) && old.source.fetched_at == new.source.fetched_at
                }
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

fn on_sheet(p: &Participant, (hp, temp): Hp) -> Participant {
    let mut p = p.clone();
    let hp = splat_campaign::party_hp::fit(hp, p.max_hp, false);
    p.set_hp(hp);
    p.temporary_hp = temp;
    (p.started.hp, p.started.temp) = (hp, temp);
    p
}

fn hp_words_for(p: &Participant, hp: Option<i64>, temp: i64) -> String {
    let hp = crate::design::fraction(display(hp), display(p.max_hp));
    let temp = match temp {
        0 => String::new(),
        temp => format!(" with {temp} temporary HP"),
    };
    format!("{} at {hp}{temp}", p.shown_name())
}

fn hp_words(rows: &[(usize, Participant)]) -> Vec<String> {
    rows.iter()
        .map(|(_, p)| hp_words_for(p, p.hp(), p.temporary_hp))
        .collect()
}

/// The Log keeps each player.
fn hp_line(rows: &[(usize, Participant)]) -> String {
    splat_campaign::and_list(&hp_words(rows))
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

    pub(crate) fn set_reads(
        &mut self,
        from: Revision,
        groups: &Arc<Vec<Arc<RunGroup>>>,
        scale: &Arc<crate::difficulty::Scale>,
    ) {
        self.reads_from = Some(from);
        self.groups = Some(Arc::clone(groups));
        self.scale = Some(Arc::clone(scale));
    }

    pub(crate) fn reads_from(&self, revision: Revision) -> bool {
        self.reads_from == Some(revision)
    }

    pub(crate) fn set_roster(
        &mut self,
        source: Option<(PathBuf, String)>,
        names: &BTreeMap<String, String>,
    ) {
        self.roster_source = source;
        self.roster_names.clone_from(names);
        self.roster_stamp = None;
    }

    pub fn refresh_roster_faults(&mut self) {
        let Some((root, path)) = &self.roster_source else {
            return;
        };
        let path = root.join(path);
        let metadata = fs::metadata(&path).ok();
        let stamp = metadata.map(|file| (file.modified().ok(), file.len()));
        if stamp.is_some() && self.roster_stamp == stamp {
            return;
        }
        self.roster_stamp = stamp;
        if stamp.is_none() {
            self.roster_faults.clear();
        } else if let Ok(text) = fs::read_to_string(&path)
            && let Ok(entry) = Entry::parse(&path.to_string_lossy(), &text)
        {
            self.roster_faults = crate::encounters::roster_faults(&entry, &self.roster_names);
        }
    }

    pub fn open(path: &Path, campaign: Uuid) -> Result<Self, String> {
        let bytes = read_saved_bytes(path)?;
        let saved = splat_combat::encounter_run::reopen_file(path, &bytes, campaign)?;
        Self::from_saved(path, bytes, saved)
    }

    fn from_saved(path: &Path, bytes: Vec<u8>, saved: SavedRun) -> Result<Self, String> {
        let (state, details) = (saved.state, saved.setup_details);
        let mut run = Self::from_state(saved.id, saved.source, saved.name, state, details);
        let mut storage = Storage::new(path.into(), saved.campaign);
        storage.holds(bytes.into());
        storage.logged = run.state.log.len();
        run.storage = Some(storage);
        run.unsaved = false;
        run.set_plan(saved.plan);
        run.recovery = saved.recovery;
        run.initiative = saved.initiative;
        run.inspiration = saved.inspiration;
        run.spent_inspiration = saved.spent_inspiration;
        run.read_only_sheets = saved.read_only_sheets;
        run.keep_party_synced = saved.keep_party_synced;
        run.page.scroll = true;
        run.carried.saved = true;
        let players = saved.party.into_iter();
        let players = players.filter(|(index, _)| *index < run.rows().len());
        let row = |(index, mark)| CarriedRow {
            mark,
            ..run.carried_row(index, CarryHp::Both)
        };
        run.carried.rows = players.map(row).collect();
        let state = &run.state;
        let first = state.here().next().map_or(0, |(row, _)| row);
        let (panel, row) = match state.phase {
            Phase::Setup => (Panel::Encounter, first),
            Phase::Running => (Panel::Reference, state.order[state.cursor]),
            Phase::Ended { .. } => (Panel::Log, first),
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

    /// Rows and their actions use the same path as the list. Saves keep their original path.
    pub(crate) fn row_path(&self) -> Option<PathBuf> {
        let path = self.path()?;
        match &self.listed_folder {
            Some(folder) => Some(folder.join(path.file_name()?)),
            None => Some(path.to_owned()),
        }
    }

    pub fn live_info(&self) -> Option<SavedRunInfo> {
        let path = self.row_path()?;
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
            label.push_str(&format!(" · Last: {last}"));
        }
        let copy_number = self.recovery.copy_number;
        if copy_number > 0 {
            label.insert_str(0, &format!("Copy {copy_number} · "));
        }
        let baseline = self
            .storage
            .as_ref()
            .and_then(|file| file.baseline.as_ref());
        let unsent = self.state.here().filter(|(row, _)| self.sheet_waits(*row));
        let mut creatures: Vec<&str> = Vec::new();
        for p in &state.participants {
            let kind = &*p.definition.name;
            // `Guard 2` is a Guard, and `Rook the Guard` is found by both names.
            let number = p.name.strip_prefix(kind).map(str::trim_start);
            let numbered = number.is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()));
            let own = (!numbered).then_some(&*p.name);
            for name in [kind].into_iter().chain(own) {
                if !creatures.contains(&name) {
                    creatures.push(name);
                }
            }
        }
        SavedRunInfo {
            id: Some(self.id),
            source: self.source,
            plan: self.plan.at(&state.phase),
            encounter: self.name.clone(),
            creatures: creatures.join(", "),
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
pub struct WordsClock {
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

    /// Whether a later read still shows the same words for this time.
    pub fn covers(self, next: Self) -> bool {
        self.at(next.made) == self.made
    }

    fn at(&self, now: u64) -> u64 {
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
    pub fn note_sheet_update(&mut self, lines: &[String]) {
        let (mut rows, mut sheets) = (BTreeSet::new(), Vec::new());
        for (at, p) in self.state.here() {
            for words in lines.iter().filter_map(|line| line.strip_prefix(&p.name)) {
                rows.insert(at);
                let words = words.trim_start_matches([':', ' ']);
                sheets.push((p.shown_name(), words.to_owned()));
            }
        }
        let removed = self.end_steps(rows);
        self.note_sheets(&sheets, removed);
    }
    pub fn participant_count(&self) -> usize {
        self.rows().len()
    }
    pub fn simulate_no_steps(&mut self) {
        self.steps.clear();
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
    details: &str,
    marks: &[(usize, &str)],
) -> Result<(), String> {
    let (participants, initiatives): (Vec<_>, Vec<_>) = participants.into_iter().unzip();
    let mut run = Run::new(source, name.into(), participants, details.to_owned())?;
    run.id = splat::character::stable_id(&format!("visual:run:{campaign}:{name}"));
    run.inspiration = Some(Inspiration::Reroll);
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
    participants: Vec<Participant>,
    details: &str,
) -> Result<crate::timeline::RunFact, String> {
    let count = participants.len();
    let mut run = Run::new(source, name.into(), participants, details.to_owned())?;
    run.id = splat::character::stable_id(&format!("visual:run:{campaign}:{name}"));
    run.fixture_state().random = Random::seeded(20_260_101);
    for index in 0..count {
        run.apply(Command::Initiative(index, Some(10 + index as i64)))?;
    }
    run.apply(Command::Begin)?;
    run.apply(Command::End(outcome.into()))?;
    run.configure_storage(campaign, directory, Initiative::default())?;
    Ok(run.timeline_fact())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::combat_sync::{CombatSync, SyncState};
    use effect::Move;
    use notes::Fix;
    use splat_campaign::party_hp::{
        Sheet,
        fixture::{Told, told},
    };
    use splat_combat::encounter_run::{NOBODY_ACTS, NOBODY_ELSE, NOBODY_PRESENT};

    fn creature() -> Entry {
        Entry::parse("monster.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Guard\nsplat_creature: {{type: humanoid, hit_points_text: '20 (3d8 + 7)'}}\nsplat_stats:\n  max_hp: {{value: 20}}\n  armor_class: {{value: 16}}\n  initiative: {{value: 2}}\nsplat_initial:\n  hp: 17\n  temporary_hp: 3\n  conditions: [Poisoned]\n  death_saves: {{successes: 1, failures: 0}}\n", Uuid::new_v4()), "\n## Actions\nSpear attack.\n").expect("schema-2 fixture")).unwrap()
    }

    /// Give row `row` a field of its stat block in every state of the run, its Undo steps too.
    pub(super) fn with_field(run: &mut Run, row: usize, group: &str, key: &str, value: Value) {
        let steps = run
            .steps
            .iter_mut()
            .filter_map(|step| step.rows.get_mut(&row));
        let steps = steps.flatten().flatten();
        for p in steps.chain(run.state.participants.get_mut(row)) {
            let fields = &mut Arc::make_mut(&mut p.definition).fields;
            if !fields.contains_key(group) {
                fields.insert(group.into(), Value::Mapping(Mapping::new()));
            }
            let group = fields.get_mut(group).and_then(Value::as_mapping_mut);
            group.unwrap().insert(key.into(), value.clone());
        }
    }

    fn rows_of(entries: impl IntoIterator<Item = Entry>) -> Vec<Participant> {
        let rows = entries.into_iter().enumerate();
        rows.map(|(i, entry)| {
            let (key, side) = (format!("slot{i}"), "enemies".into());
            Participant::new(key, side, entry, &Mapping::new(), true).unwrap()
        })
        .collect()
    }

    fn guards() -> Vec<Participant> {
        rows_of(vec![creature(); 3])
    }

    pub(super) fn run() -> Run {
        Run::new(Uuid::new_v4(), "Ambush".into(), guards(), "DM notes".into()).unwrap()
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
        run.steps
            .iter()
            .filter(|s| s.applied())
            .map(|step| step.words.as_str())
            .collect()
    }

    fn health(run: &Run, row: usize) -> Hp {
        hp_of(run.row(row))
    }

    fn json(run: &Run) -> serde_json::Value {
        serde_json::to_value(run.state()).unwrap()
    }

    #[test]
    fn a_run_folder_that_went_is_named_and_never_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let error = Run::list(&gone, Uuid::nil()).err().unwrap();
        assert_eq!(error, RunFolderFault::Missing(gone.clone()));
        assert_eq!(
            error.message(),
            format!(
                "Splat cannot find the run folder {}. It may have been moved or renamed. Choose its new place, or put it back.",
                gone.display()
            )
        );
        let file = dir.path().join("a file");
        fs::write(&file, "").unwrap();
        let error = Run::list(&file.join("runs"), Uuid::nil()).err().unwrap();
        let message = error.message();
        assert!(message.contains(": A folder in its path is a file."));
        assert!(message.contains("Move the file out of the folder’s path, then press F5."));
        assert!(!message.contains("permission"));

        let campaign = dir.path().join("Campaign");
        fs::create_dir_all(&campaign).unwrap();
        let mut run = started();
        stored(&mut run, &campaign.join("Runs"));
        let moved = dir.path().join("Moved campaign");
        fs::rename(&campaign, &moved).unwrap();
        run.play(Command::Damage(0, 1));
        run.autosave();
        // One note says what was refused and why, until the folder comes back.
        run.undo();
        let [note] = &run.notes()[..] else { panic!() };
        let why = "was not undone. The run file is gone.";
        assert!(note.words.contains(why), "{}", note.words);
        fs::rename(&moved, &campaign).unwrap();
        run.autosave();
        assert!(run.notes().is_empty() && !run.needs_save());
        fs::rename(&campaign, &moved).unwrap();
        run.play(Command::Damage(0, 1));
        run.autosave();
        let said = run.notes().remove(0);
        assert!(said.words.starts_with("The run file is gone."));
        assert!(!campaign.exists() && run.needs_save());
        assert!(!run.request_close() && run.closing(), "the DM may close it");
        let id = run.id;
        let path = run.path().unwrap().to_owned();
        let folder = campaign.join("Runs");
        let live = json(&run);
        let original = moved.join("Runs").join(path.file_name().unwrap());
        let before = fs::read(&original).unwrap();
        let why = RunFolderFault::Missing(folder.clone()).open_fight_message();
        for missing in [&campaign, &folder] {
            run.fix(said.choices[0].1.clone());
            assert!(!missing.exists(), "retry recreated {}", missing.display());
            assert!(run.closing() && run.needs_save());
            assert!(run.copy_failure.as_ref().unwrap().contains(&why));
            assert_eq!(run.id, id);
            assert_eq!(run.path(), Some(path.as_path()));
            assert_eq!(json(&run), live);
            assert_eq!(fs::read(&original).unwrap(), before);
            fs::create_dir(missing).unwrap();
        }
        // The DM put the folder back. Only the file is missing, so a copy can now be saved.
        run.fix(said.choices[0].1.clone());
        assert_ne!(run.id, id);
        assert!(!run.needs_save() && run.copy_failure.is_none());
        assert_eq!(json(&run), live);
        let saved = Run::open(run.path().unwrap(), run.storage.as_ref().unwrap().campaign);
        assert_eq!(json(&saved.unwrap()), json(&run));
        // The save at the close finds it gone: the same answer.
        fs::remove_dir_all(&campaign).unwrap();
        run.dismiss_dialog();
        assert!(!run.request_close() && run.closing() && run.save_problem().is_some());
    }

    #[test]
    fn a_renamed_run_is_found_and_two_files_of_one_run_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let renamed = dir.path().join("Bridge fight.json");
        fs::rename(run.path().unwrap(), &renamed).unwrap();
        let find = || check_run(dir.path(), campaign, run.id, &Default::default());
        assert_eq!(find().unwrap(), renamed);
        fs::copy(&renamed, dir.path().join("conflict.json")).unwrap();
        let error = find().unwrap_err().message();
        assert!(error.contains("Bridge fight.json") && error.contains("conflict.json"));
        let rows = Run::list(dir.path(), campaign).unwrap().runs;
        let twice = rows
            .iter()
            .filter(|row| row.label.contains("Two files have this fight"));
        assert_eq!(twice.count(), 2);
        fs::remove_file(dir.path().join("conflict.json")).unwrap();
        // The renamed file keeps its identity, and the fight that is saved again gets its own.
        let id = run.id;
        run.play(Command::Damage(0, 1));
        run.autosave();
        let again = run.notes().remove(0).choices.remove(0);
        assert_eq!(again.0, "Save it again");
        run.fix(again.1);
        assert!(run.id != id && !run.needs_save());
        let rows = Run::list(dir.path(), campaign).unwrap().runs;
        let ids: BTreeSet<_> = rows.iter().filter_map(|row| row.id).collect();
        assert_eq!(ids, [id, run.id].into());
    }

    #[test]
    fn a_resumed_setup_waits_for_unread_rows_and_reads_the_roster_again() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Ambush.md");
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Ambush\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n| Enemies | 1 | [[Guard]] | Scout | HP lots | Keep this row %% splat slot=slot0 %% |\n| Enemies | 1 | [[Guard]] | Captain | AC lots | Second fault %% splat slot=slot1 %% |\n",
            Uuid::new_v4()
        );
        fs::write(&source, &text).unwrap();
        let mut run = run();
        run.set_roster(
            Some((dir.path().to_owned(), "Ambush.md".into())),
            &BTreeMap::new(),
        );
        for (index, total) in [20, 15, 10].into_iter().enumerate() {
            run.play(Command::Initiative(index, Some(total)));
        }
        let state = json(&run);
        let faults = |run: &mut Run| {
            run.refresh_roster_faults();
            let names = run.roster_faults.iter().map(|fault| fault.name.clone());
            names.collect::<Vec<_>>()
        };
        assert!(run.apply(Command::Begin).is_err());
        assert_eq!(faults(&mut run), ["Scout", "Captain"]);
        assert_eq!(json(&run), state);
        fs::remove_file(&source).unwrap();
        assert!(faults(&mut run).is_empty(), "no fault of a note that went");
        let partial = text.replace("HP lots", "HP +5");
        fs::write(&source, &partial).unwrap();
        assert_eq!(faults(&mut run), ["Captain"]);
        assert!(run.apply(Command::Begin).is_err());
        let repaired = partial.replace("AC lots", "AC +2");
        fs::write(&source, &repaired).unwrap();
        run.play(Command::Begin);
        assert_eq!(fs::read_to_string(&source).unwrap(), repaired);
    }

    #[test]
    fn damage_uses_temporary_hp_healing_caps_and_undo_restores_state() {
        let mut run = run();
        let other = health(&run, 1);
        run.play(Command::Damage(0, 8));
        assert_eq!((health(&run, 0), health(&run, 1)), ((Some(12), 0), other));
        run.undo();
        assert_eq!(health(&run, 0), (Some(17), 3));
        run.play(Command::Heal(0, 10));
        run.play(Command::TempHp(0, 9));
        run.play(Command::TempHp(0, 4));
        assert_eq!(health(&run, 0), (Some(20), 4), "temporary HP is replaced");
        run.play(Command::Damage(0, 30));
        // Zero HP still needs a turn for death saves.
        assert!(run.row(0).hp() == Some(0) && run.row(0).present);
        assert_eq!(run.row(0).successes, 1, "no guessed ruling");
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

    /// Every set of three rows that act, three times over, from each row's turn. A row that does
    /// not act is absent or a monster at 0 HP.
    #[test]
    fn turns_follow_the_fixed_schedule_through_presence_death_and_undo() {
        let schedule: Vec<(u64, usize)> = (1..=9)
            .flat_map(|round| (0..3).map(move |row| (round, row)))
            .collect();
        let acts = |mask: u8, row: usize| mask & (1 << row) != 0;
        let after =
            |slot: usize, mask| (slot + 1..schedule.len()).find(|&at| acts(mask, schedule[at].1));
        let expect = |run: &Run, slot, mask, dead: bool, case: &str| {
            let (round, row) = schedule[slot];
            // The dead keep the turn on which they died. The absent have none.
            let current = (dead || acts(mask, row)).then_some(row);
            let next = after(slot, mask).map(|at| schedule[at].1);
            let now = (run.state().round, run.current(), run.next_up());
            assert_eq!(
                now,
                (round, current, next),
                "{case}, slot {slot}, {mask:03b}"
            );
            let mut listed: Vec<usize> = (0..3).collect();
            listed.sort_by_key(|&row| !acts(mask, row) && current != Some(row));
            assert_eq!(run.state().listed(), listed, "{case}, {mask:03b}");
        };
        let masks = (0..8).flat_map(|a| (0..8).map(move |b| (a, b)));
        let starts = [false, true].map(|dead| (0..3).map(move |start| (dead, start)));
        for ((dead, start), (first, second)) in starts
            .into_iter()
            .flatten()
            .flat_map(|start| masks.clone().map(move |masks| (start, masks)))
        {
            let case = format!("dead {dead}, start {start}, {first:03b}, {second:03b}, 111");
            let mut run = started();
            for _ in 0..start {
                run.play(Command::Next);
            }
            let (mut slot, mut now) = (start, 0b111);
            for mask in [first, second, 0b111] {
                let changed = mask ^ now;
                for row in (0..3).filter(|&row| acts(changed, row)) {
                    let (was, before) = (slot, now);
                    now ^= 1 << row;
                    run.play(match (dead, acts(mask, row)) {
                        (true, false) => Command::Damage(row, 99),
                        (true, true) => Command::Heal(row, 5),
                        (false, acts) => Command::Presence(row, acts),
                    });
                    // An absent row gives its turn away at once, when another one can take it.
                    if !dead && !acts(now, schedule[slot].1) {
                        slot = after(slot, now).unwrap_or(slot);
                    }
                    expect(&run, slot, now, dead, &case);
                    run.undo();
                    expect(&run, was, before, dead, &case);
                    run.redo();
                    expect(&run, slot, now, dead, &case);
                }
                let steps = run.step_count();
                if let Some(next) = after(slot, mask) {
                    run.play(Command::Next);
                    expect(&run, next, mask, dead, &case);
                    run.undo();
                    expect(&run, slot, mask, dead, &case);
                    run.play(Command::Next);
                    slot = next;
                } else {
                    let why = if dead { NOBODY_ACTS } else { NOBODY_PRESENT };
                    assert_eq!(run.apply(Command::Next), Err(why.into()), "{case}");
                    assert_eq!(run.step_count(), steps, "refused Next, {case}");
                }
                expect(&run, slot, mask, dead, &case);
            }
        }
    }

    #[test]
    fn a_dice_roll_stays_in_the_log_and_is_not_an_undo_step() {
        let mut run = started();
        let whole = health(&run, 0);
        run.play(Command::Damage(0, 3));
        let label = run.undo_label();
        run.fixture_state().random = Random::controlled([4, 5]);
        run.roll_dice("1d6").unwrap();
        let line = run.last_log().clone();
        assert!(line.starts_with("DM roll 1d6:") && line.ends_with("= 4."));
        assert_eq!(run.undo_label(), label);
        run.undo();
        assert_eq!(health(&run, 0), whole, "Undo takes back the damage");
        assert!(run.state().log.contains(&line), "the roll stays in the Log");
        let before = ResultOrder::latest();
        run.roll_dice("1d6").unwrap();
        assert!(ResultOrder::latest() > before && run.redo_label().is_none());
        assert!(run.last_log().ends_with("= 5."), "the dice go on");
        let log = run.log_len();
        assert!(run.roll_dice("1d").is_err());
        assert_eq!(run.log_len(), log);
        // A table roll is a step. A player's own dice take no draw from the run's stream.
        let before = json(&run);
        let typed = run.roll_table(gems("gifts", Some(2), "A potion")).unwrap();
        assert_eq!(typed.line, "Typed 2 on 1d2: A potion");
        run.undo();
        assert_eq!(json(&run), before);
    }

    #[test]
    fn a_fight_begins_when_each_present_row_has_initiative_and_valid_hp() {
        let mut run = run();
        let names = names(&run, 0..3);
        let refused = |run: &mut Run| run.apply(Command::Begin).unwrap_err();
        assert_eq!(
            refused(&mut run),
            format!(
                "{}, {} and {} need initiative.",
                names[0], names[1], names[2]
            )
        );
        run.fixture_state().random = Random::controlled([12]);
        for _ in 0..2 {
            run.play(Command::RollInitiative(0));
            assert_eq!(run.row(0).initiative, Some(14), "Undo puts the dice back");
            run.undo();
        }
        run.play(Command::RollInitiative(0));
        run.play(Command::Initiative(1, Some(14)));
        run.play(Command::Initiative(2, Some(5)));
        run.play(Command::Move(1, 0));
        assert!(run.apply(Command::Move(0, 2)).is_err(), "no tie with it");
        run.fixture_row(0).max_hp = None;
        assert_eq!(refused(&mut run), format!("{} needs valid HP.", names[0]));
        assert!(run.apply(Command::Health(0, Some(21), Some(20))).is_err());
        run.play(Command::Health(0, Some(17), Some(20)));
        // Someone absent needs neither, until the DM marks them present.
        run.fixture_row(2).set_hp(None);
        run.fixture_row(2).max_hp = None;
        run.play(Command::Presence(2, false));
        run.play(Command::Begin);
        assert_eq!(run.current(), Some(1), "the DM's tie order");
        assert!(run.apply(Command::RollInitiative(0)).is_err());
        assert!(run.apply(Command::Initiative(0, None)).is_err());
        assert!(run.apply(Command::Health(0, None, Some(20))).is_err());
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        assert_eq!(
            run.apply(Command::Presence(2, true)).unwrap_err(),
            format!(
                "{} needs valid HP. Set current and maximum HP in Edit first.",
                names[2]
            )
        );
        run.play(Command::Health(2, Some(9), None));
        run.play(Command::Health(2, Some(9), Some(20)));
        run.play(Command::Presence(2, true));
        for _ in 0..3 {
            run.undo();
        }
        assert!(run.row(2).hp().is_none() && !run.row(2).present);
    }

    #[test]
    fn conditions_notes_and_the_ending_are_undo_steps_with_their_names() {
        let mut run = started();
        // Its creature is the name of the row, also with the words of a step in it.
        run.fixture_row(0).name = "Envoy to Ash, for Hire".into();
        let names = names(&run, 0..3);
        for (command, label) in [
            (Command::Condition(0, "Prone".into()), "add Prone on"),
            (
                Command::Condition(0, "poisoned 2 rounds".into()),
                "change Poisoned on",
            ),
            (
                Command::Condition(0, "Wreathed in cinders".into()),
                "add effect Wreathed in cinders on",
            ),
            (Command::RemoveCondition(0, 1), "remove Prone from"),
            (Command::Concentration(0, true), "start concentration for"),
            (Command::Concentration(0, false), "stop concentration for"),
            (
                Command::Condition(0, "Exhaustion (2)".into()),
                "add Exhaustion (2) on",
            ),
            (Command::Note(0, "Used a spell slot".into()), "note on"),
            (Command::DeathSaves(0, 2, 1), "death saves of"),
        ] {
            let before = json(&run);
            run.play(command.clone());
            assert_eq!(run.undo_label(), format!("Undo: {label} {}", names[0]));
            let (act, link) = label.rsplit_once(' ').unwrap();
            let who = format!(" {link} {}", names[0]);
            assert_eq!(run.undo_short(), [act, &who]);
            run.undo();
            assert_eq!(
                json(&run)["participants"],
                before["participants"],
                "{label}"
            );
            run.play(command);
        }
        // A step for two creatures names neither of them as the one.
        for (hits, short) in [
            ([(0, 1), (1, 2)], ["damage", " for 2 participants"]),
            (
                [(1, 1), (1, 2)],
                ["2 changes", &*format!(" to {}", names[1])],
            ),
        ] {
            let hits = hits.map(|(row, hit)| Command::Damage(row, hit));
            run.play(Command::Several(hits.into()));
            assert_eq!(run.undo_short(), short);
        }
        for (commands, act) in [
            (
                [Command::Hit(0, 4, "Spear".into()), Command::Damage(1, 4)],
                "4 damage",
            ),
            ([Command::Heal(0, 1), Command::Heal(1, 2)], "healing"),
            (
                [Command::TempHp(0, 5), Command::TempHp(1, 6)],
                "temporary HP",
            ),
        ] {
            run.play(Command::Several(commands.into()));
            assert_eq!(run.undo_short(), [act, " for 2 participants"]);
            run.undo();
        }
        let both = [Command::Damage(0, 1), Command::Heal(1, 2)];
        run.play(Command::Several(both.into()));
        assert_eq!(run.undo_short(), ["2 changes", ""]);
        let both = [0, 1].map(|row| Command::Condition(row, "Vulnerable to fire".into()));
        run.play(Command::Several(both.into()));
        assert_eq!(run.undo_short()[0], "add effect Vulnerable to fire");
        (0..4).for_each(|_| run.undo());
        assert_eq!(
            run.row(0).conditions,
            vec!["Poisoned 2", "Wreathed in cinders", "Exhaustion (2)"]
        );
        assert!(
            run.apply(Command::Condition(0, "Exhaustion (2)".into()))
                .is_err()
        );
        assert!(
            run.apply(Command::Continue).is_err(),
            "a live fight has no ending"
        );
        run.play(Command::End("Enemies fled".into()));
        assert!(run.last_log().ends_with("Outcome: Enemies fled."));
        assert!(run.apply(Command::Damage(0, 2)).is_err());
        run.undo();
        assert_eq!(run.state().phase, Phase::Running);
        assert_eq!(run.redo_label(), None, "Undo End ends that step");
        assert_eq!(run.outcome.as_str(), "Enemies fled");
        assert!(
            run.drafts()
                .iter()
                .any(|(_, draft)| *draft == Draft::Outcome)
        );
    }

    /// Each hit on a concentrating row gives it one more save, its DC 10, or half
    /// the damage if that is more, and at most 30. The oldest save is first.
    #[test]
    fn each_hit_on_a_concentrating_row_owes_a_save() {
        let mut run = started();
        for row in [1, 2] {
            run.play(Command::Concentration(row, true));
        }
        assert_eq!(run.conc_save_dc(2), None);
        run.play(Command::TempHp(2, 100));
        for (damage, dc) in [(5, 10), (30, 15), (80, 30)] {
            run.play(Command::Damage(2, damage));
            assert_eq!(run.row(2).conc_saves().last(), Some(&dc), "{damage}");
        }
        assert_eq!(run.conc_save_dc(1), None, "only the row that took it");
        assert!(
            run.row_menu(2)
                .iter()
                .any(|(heading, _)| heading == "Concentration save, DC 10, 2 more due after it")
        );
        run.undo();
        assert_eq!(run.row(2).conc_saves(), [10, 15], "Undo of a hit");
        run.play(Command::ConcSave(2, true));
        assert_eq!(run.conc_save_dc(2), Some(15), "in order");
        // The damage dealt, also what temporary HP takes of it.
        run.play(Command::TempHp(1, 30));
        run.play(Command::Damage(1, 40));
        assert_eq!(run.conc_save_dc(1), Some(20));
        let choices = |run: &Run| {
            let sections = run.row_menu(1).into_iter();
            let mut saves = sections.filter(|(heading, _)| heading.starts_with("Concentration"));
            let items = saves.next().map(|(_, items)| items).unwrap_or_default();
            items
                .into_iter()
                .map(|(words, _)| words)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            choices(&run),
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
        assert_eq!(choices(&run)[0], "Roll the save (+3)");
        let name = names(&run, 0..3)[1].clone();
        for (die, made, result) in [(16, false, "failed"), (17, true, "made")] {
            run.fixture_state().random = Random::controlled([die]);
            run.row_choice(1, rolling::RowChoice::ConcRoll);
            assert_eq!(run.row(1).concentrates(), made);
            let label = format!("Undo: concentration save {result} for {name}");
            assert_eq!(run.undo_label(), label);
            assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (None, Some(15)));
            run.undo();
            assert_eq!(
                (run.conc_save_dc(1), run.conc_save_dc(2)),
                (Some(20), Some(15))
            );
        }
        run.play(Command::ConcSave(1, false));
        run.play(Command::Concentration(2, false));
        for row in [1, 2] {
            assert!(run.row(row).conc_saves().is_empty() && !run.row(row).concentrates());
        }
        // A correction is not damage, whatever the row's name says.
        run.play(Command::Concentration(0, true));
        run.play(Command::Health(0, Some(5), Some(20)));
        assert_eq!(run.conc_save_dc(0), None);
    }

    #[test]
    fn a_named_turn_matches_one_row_even_when_only_the_case_differs() {
        let mut rows = guards();
        rows[0].name = "Red wolf".into();
        rows[1].name = "Red Wolf".into();
        let mut run = Run::new(Uuid::new_v4(), "Ambush".into(), rows, String::new()).unwrap();
        assert_eq!(names(&run, 0..2), ["Red wolf 1", "Red Wolf 2"]);
        begin(&mut run);
        run.play(Command::Condition(
            2,
            "Slowed 1 round, end of RED WOLF 2’s turn".into(),
        ));
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        run.play(Command::Next);
        assert_eq!(run.row(2).conditions.last().unwrap(), "Slowed · last round");
        run.play(Command::Next);
        assert_eq!(run.row(2).conditions.last().unwrap(), "Slowed · time is up");
        let mut extra = guards();
        extra[0].name = "red wolf".into();
        command::number_added(run.rows(), &mut extra[..1]);
        assert_eq!(extra[0].name, "red wolf 3");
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
        let participants = rows_of([drake, mage, creature()]);
        let mut run =
            Run::new(Uuid::new_v4(), "Ambush".into(), participants, String::new()).unwrap();
        begin(&mut run);
        // Row 2 joined late and has no initiative yet: it acts last.
        run.fixture_row(2).initiative = None;
        let names = names(&run, 0..3);
        let hold = format!("Hold Person 2 rounds, start of {}’s turn", names[1]);
        run.play(Command::Condition(2, hold));
        run.play(Command::Condition(0, "Lair action at 12".into()));
        run.play(Command::Condition(0, "Rally at 25".into()));
        run.play(Command::Counter(0, 1, Move::Spend));
        run.play(Command::Counter(0, 2, Move::Recharge));
        let counters = |run: &Run| run.row(0).conditions[1..3].to_vec();
        let spent = ["Legendary actions 1 of 2", "Fire Breath spent"];
        assert_eq!(counters(&run), spent);
        run.play(Command::Next);
        assert!(
            run.last_log().ends_with("’s turn."),
            "from 20 to 15 passes no count"
        );
        assert_eq!(run.row(2).conditions[1], "Hold Person · last round");
        let reminders = |run: &Run| run.turn_reminders().map(|all| all.whole);
        let due = format!("{}: Hold Person · last round", names[2]);
        assert_eq!(
            reminders(&run),
            Some(due),
            "the caster's turn reminds of it"
        );
        run.play(Command::Next);
        assert!(run.last_log().ends_with("’s turn. Lair action at 12."));
        assert!(reminders(&run).unwrap().starts_with("Lair action at 12"));
        // The start of the drake's turn: every use back, and the spent breath rolls.
        run.fixture_state().random = Random::controlled([6]);
        for _ in 0..2 {
            run.play(Command::Next);
            let line = run.last_log();
            assert!(line.ends_with(&format!(
                "{}: Fire Breath: rolled 6, ready again.",
                names[0]
            )));
            assert!(line.contains("’s turn. Rally at 25.") && !line.contains("Lair action"));
            // The refill stands in the turn that it starts, not in the turn before.
            let refill = format!("{}: Legendary actions back to 2.", names[0]);
            let said = run.state().log.iter().filter(|it| it.contains(&refill));
            assert!(line.contains(&refill) && said.count() == 1, "{line}");
            let said = "Rally at 25 · Fire Breath: rolled 6, ready again";
            assert_eq!(reminders(&run), Some(said.into()));
            assert_eq!(
                counters(&run),
                ["Legendary actions 2 of 2", "Fire Breath ready"]
            );
            run.undo();
            assert_eq!(counters(&run), spent);
        }
        run.play(Command::Next);
        run.play(Command::Next);
        assert_eq!(run.row(2).conditions[1], "Hold Person · time is up");
        run.play(Command::Counter(0, 2, Move::Recharge));
        run.fixture_state().random = Random::controlled([1]);
        run.play(Command::Next);
        run.play(Command::Next);
        assert!(
            run.last_log()
                .ends_with("Fire Breath: rolled 1, still spent.")
        );
        // A counter is its place in the stat block, not its name: `Fly 10 rounds` typed on the
        // row is a timer beside the spent counter, and the file keeps both.
        let fly = |run: &Run| run.row(1).conditions[1..].to_vec();
        run.play(Command::Counter(1, 1, Move::Spend));
        run.play(Command::Condition(1, "Fly 10 rounds".into()));
        assert_eq!(
            fly(&run),
            ["Fly 1 of 2", "Fly 1 of 1", "Shield 1 of 1", "Fly 10"]
        );
        let file = serde_json::to_string(run.row(1)).unwrap();
        let reopened: Participant = serde_json::from_str(&file).unwrap();
        assert_eq!(reopened.conditions, run.row(1).conditions);
        run.undo();
        run.undo();
        assert_eq!(fly(&run), ["Fly 2 of 2", "Fly 1 of 1", "Shield 1 of 1"]);
        // What counts on the turn of a creature that is out. A dead one's place still passes, but
        // it rolls no recharge. An absent or a removed one has no place, and what it did to
        // another row stays there with its name. Its own timers stand still, and for a removed one
        // also those that count on another turn.
        run.play(Command::Condition(
            2,
            "Slowed 3 rounds, end of Guard 1’s turn".into(),
        ));
        let slowed = |run: &Run| {
            let slowed = run.row(2).conditions.last().unwrap();
            let clock = slowed.clock_words(|key| run.name_even_if_gone(key));
            (slowed.words(), clock.unwrap())
        };
        let clock = "goes down at the end of Guard 1’s turn";
        run.play(Command::Condition(0, "Bless 3 rounds".into()));
        run.play(Command::Condition(
            0,
            "Dazed 9 rounds, end of Guard 2’s turn".into(),
        ));
        let own = |run: &Run| {
            let own = run.row(0).conditions.iter().rev().take(2);
            Vec::from_iter(own.map(Condition::words))
        };
        for (out, words, dazed) in [
            (Command::Damage(0, 99), "Slowed · last round", "Dazed 7"),
            (Command::Presence(0, false), "Slowed 3", "Dazed 7"),
            (Command::Remove(0), "Slowed 3", "Dazed 9"),
        ] {
            run.play(out);
            run.fixture_state().random = Random::controlled([]);
            next_turns(&mut run, 4);
            assert_eq!(slowed(&run), (words.to_owned(), clock.to_owned()));
            assert_eq!(own(&run), [dazed, "Bless 3"]);
            assert_eq!(counters(&run)[1], "Fire Breath spent");
            for _ in 0..5 {
                run.undo();
            }
            assert_eq!(slowed(&run).0, "Slowed 3");
        }
    }

    /// Setup names the creature that Start round 1 gives the turn to.
    #[test]
    fn a_monster_at_zero_hp_never_goes_first() {
        for (keep, dead, first) in [
            (false, &[0][..], Some(1)),
            (true, &[0], Some(0)),
            (false, &[0, 1, 2], None),
            (true, &[0, 1, 2], Some(0)),
        ] {
            let mut run = run();
            run.initiative.dead_keep_turns = keep;
            for (row, total) in [20, 15, 10].into_iter().enumerate() {
                run.play(Command::Initiative(row, Some(total)));
            }
            for row in dead {
                run.play(Command::Health(*row, Some(0), Some(20)));
            }
            let place = run.state().first_turn(run.initiative());
            assert_eq!(place.map(|place| run.state().order[place]), first);
            let blocked = run.setup_blocked();
            assert_eq!(run.apply(Command::Begin).err(), blocked);
            assert_eq!(run.current(), first, "{keep}, {dead:?}, {blocked:?}");
        }
    }

    type ToZero = (&'static str, fn(&mut Run), &'static str);

    /// Each way to 0 HP, for a monster and for an NPC of the party, under both campaign rules.
    #[test]
    fn at_zero_hp_concentration_ends_and_a_monster_leaves_the_turn_order() {
        let set: fn(&mut Run) = |run| run.play(Command::Health(1, Some(0), Some(20)));
        let ways: [ToZero; 5] = [
            (
                "damage",
                |run| run.play(Command::Damage(1, 99)),
                "99 damage to Guard 2, concentration ends",
            ),
            (
                "Correct",
                set,
                "HP set to 0/20 on Guard 2, concentration ends",
            ),
            (
                "Amount",
                |run| {
                    run.select(1);
                    run.edit_amount("=0".into());
                    run.enter();
                },
                "HP set to 0/20 on Guard 2, concentration ends",
            ),
            (
                "one amount for two rows",
                |run| {
                    let hits = [(0, 9), (1, 18)].map(|(row, hit)| Command::Damage(row, hit));
                    run.fixture_row(1).temporary_hp = 0;
                    run.play(Command::Several(hits.into()));
                },
                "damage for 2 participants, concentration ends",
            ),
            (
                "two hits on one row",
                |run| {
                    let hits = [9, 18].map(|hit| Command::Damage(1, hit));
                    run.play(Command::Several(hits.into()));
                },
                "9 damage to Guard 2 and 18 damage to Guard 2, concentration ends",
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (way, act, label) in ways {
            for (side, keep) in [("enemies", false), ("enemies", true), ("party", false)] {
                let case = format!("{way}, {side}, keep {keep}");
                let out = side == "enemies" && !keep;
                let campaign = Uuid::new_v4();
                let mut run = run();
                run.fixture_row(1).side = side.into();
                let rule = Initiative {
                    dead_keep_turns: keep,
                    ..Initiative::default()
                };
                run.configure_storage(campaign, dir.path(), rule).unwrap();
                begin(&mut run);
                run.play(Command::Concentrate(1, "Hold Person".into()));
                let (up, down) = ([0, 1, 2], if out { [0, 2, 1] } else { [0, 1, 2] });
                let stands = |run: &Run, up: [usize; 3]| {
                    let order = (run.state().listed(), run.next_up(), run.current());
                    assert_eq!(order, (up.into(), Some(up[1]), Some(0)), "{case}");
                };
                let dead = |run: &Run| {
                    stands(run, down);
                    let p = run.row(1);
                    assert_eq!((p.hp(), p.concentrates()), (Some(0), false), "{case}");
                    assert!(
                        p.conc_saves().is_empty() && p.conc_spell().is_none(),
                        "{case}"
                    );
                };
                act(&mut run);
                dead(&run);
                assert_eq!(run.undo_label(), format!("Undo: {label}"), "{case}");
                dead(&close_and_reopen(&mut run, campaign));
                run.undo();
                stands(&run, up);
                assert_eq!(run.row(1).conc_spell(), Some("Hold Person"), "{case}");
                run.redo();
                dead(&run);
                // Alt+A and the menu give the other choice, and one press takes it back.
                let choice = match (side, keep) {
                    ("party", _) => "Mark absent",
                    (_, true) => "Skip its turns",
                    (_, false) => "Keep its turns",
                };
                assert_eq!(run.turns_action(1).0, choice, "{case}");
                run.toggle_turns(1);
                stands(&run, if out { up } else { [0, 2, 1] });
                run.toggle_turns(1);
                dead(&run);
                run.play(Command::Heal(1, 5));
                stands(&run, up);
            }
        }
    }

    /// Row 1 holds row 2 with a spell and has an effect of its own. The DM takes a row out: in
    /// Setup and in the fight, with the turn or not, alive, dead, absent.
    #[test]
    fn a_removed_creature_leaves_the_fight_and_undo_brings_all_of_it_back() {
        type Case = (&'static str, bool, fn(&mut Run), usize, [usize; 2], usize);
        let cases: [Case; 9] = [
            ("in Setup", false, |_| {}, 1, [0, 2], 2),
            (
                "in Setup, the first of the file",
                false,
                |_| {},
                0,
                [1, 2],
                1,
            ),
            ("another one", true, |_| {}, 1, [0, 2], 0),
            ("the one on turn", true, |_| {}, 0, [1, 2], 1),
            (
                "the last one of the round, on turn",
                true,
                |run| drop(next_turns(run, 2)),
                2,
                [0, 1],
                0,
            ),
            (
                "a dead one",
                true,
                |run| run.play(Command::Damage(1, 99)),
                1,
                [0, 2],
                0,
            ),
            (
                "an absent one",
                true,
                |run| run.play(Command::Presence(1, false)),
                1,
                [0, 2],
                0,
            ),
            (
                "one that died on its turn",
                true,
                |run| run.play(Command::Damage(0, 99)),
                0,
                [1, 2],
                1,
            ),
            (
                "the one on turn, before a dead one",
                true,
                |run| run.play(Command::Damage(1, 99)),
                0,
                [1, 2],
                2,
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (case, starts, prepare, row, order, current) in cases {
            let mut run = run();
            let campaign = stored(&mut run, dir.path());
            for (row, total) in [20, 15, 10].into_iter().enumerate() {
                run.play(Command::Initiative(row, Some(total)));
            }
            run.play(Command::Condition(1, "Bless 3 rounds".into()));
            run.play(Command::Concentrate(1, "Hold Person".into()));
            run.play(Command::Condition(
                2,
                "Held 9 rounds, end of Guard 2’s turn".into(),
            ));
            if starts {
                run.play(Command::Begin);
            }
            prepare(&mut run);
            // The next turn starts without the row: its own time stands still.
            let next = current + 1;
            let dazed = format!("Dazed 1 round, start of Guard {next}’s turn");
            run.play(Command::Condition(row, dazed));
            // What that start moves on a row that stays still moves.
            let slowed = format!("Slowed 9 rounds, start of Guard {next}’s turn");
            run.play(Command::Condition(current, slowed));
            run.select(row);
            let (before, log) = (json(&run), run.log_len());
            let on_turn = run.current() == Some(row);
            let round = run.state().round + u64::from(on_turn && current < row);
            let slowed = if on_turn { "Slowed 8" } else { "Slowed 9" };
            let gone = |run: &Run| {
                let state = run.state();
                assert_eq!(state.order, order, "{case}");
                let turn = starts.then_some(current);
                assert_eq!((run.current(), state.round), (turn, round), "{case}");
                let here: Vec<_> = state.here().map(|(row, _)| row).collect();
                let mut stay = order;
                stay.sort_unstable();
                assert_eq!(here, stay, "{case}");
                assert_eq!(
                    *run.row(current).conditions.last().unwrap(),
                    *slowed,
                    "{case}"
                );
                assert!(run.state().has(run.key_row()), "{case}");
                assert_ne!(run.page.selected, row, "{case}");
                assert_eq!(run.rows().len(), 3, "the other rows keep their numbers");
            };
            let timers = run.row(row).conditions.clone();
            run.play(Command::Remove(row));
            gone(&run);
            assert_eq!(run.row(row).conditions, timers, "{case}");
            assert_eq!(
                run.page.selected, current,
                "the turn or the next row, {case}"
            );
            assert_eq!(run.log_len(), log + 1, "one line, {case}");
            let label = format!("Undo: remove Guard {} from the fight", row + 1);
            assert_eq!(run.undo_label(), label, "{case}");
            gone(&close_and_reopen(&mut run, campaign));
            run.undo();
            assert_eq!(json(&run), before, "{case}");
            run.redo();
            gone(&run);
            if !starts {
                run.play(Command::Begin);
            }
            run.play(Command::Next);
            assert_ne!(run.current(), Some(row), "{case}");
        }

        // Its turn goes to nobody who cannot take one: a dead one, an absent one, no one at all.
        let mut run = started();
        run.play(Command::Damage(1, 99));
        run.play(Command::Presence(2, false));
        let before = json(&run);
        assert_eq!(run.apply(Command::Remove(0)).unwrap_err(), NOBODY_ELSE);
        assert_eq!((json(&run), run.current()), (before, Some(0)));
        run.play(Command::Presence(2, true));
        run.play(Command::Remove(0));
        assert_eq!(run.current(), Some(2));
        run.play(Command::Remove(1));
        assert_eq!(run.apply(Command::Remove(2)).unwrap_err(), NOBODY_ELSE);

        // The same when a creature that died on its own turn still has the turn. The dead can go
        // when nobody is left who acts, but not the one on turn.
        let mut run = started();
        for row in [2, 0] {
            run.play(Command::Damage(row, 99));
        }
        let before = json(&run);
        assert_eq!(run.apply(Command::Remove(1)).unwrap_err(), NOBODY_ELSE);
        assert_eq!(json(&run), before);
        assert_eq!(run.next_words().unwrap(), "Next: Guard 2");
        run.play(Command::Damage(1, 99));
        assert_eq!(
            (run.current(), run.next_words().unwrap()),
            (Some(0), NOBODY_ACTS.into())
        );
        assert_eq!(run.apply(Command::Next).unwrap_err(), NOBODY_ACTS);
        run.play(Command::Remove(1));
        assert_eq!(run.apply(Command::Remove(0)).unwrap_err(), NOBODY_ELSE);
        assert_eq!(
            (run.current(), run.state().order.as_slice()),
            (Some(0), &[0, 2][..])
        );
    }

    /// What would be lost with the creature stops its removal, by the menu and by Redo.
    #[test]
    fn a_creature_with_something_that_waits_stays_and_says_what() {
        let typed = |run: &mut Run, field, words: &str| {
            let key = run.row(1).key.clone();
            run.type_in(&key, field, words);
        };
        let aim = |run: &mut Run| {
            let save = "Dexterity Saving Throw: DC 13. Failure: 7 (2d6) Fire damage. Success: Half damage.";
            let mut links = splat::content::dice_text::find(save, "Breath").into_iter();
            let link = links.next().unwrap().link;
            run.roll_link(crate::rolls::Ask {
                intent: crate::rolls::Intent::Action,
                link,
                occurrence: None,
                mode: crate::rolls::Mode::Normal,
                roller: Some(0),
                entry: "Guard".into(),
                inspired: false,
            });
        };
        type Waits<'a> = &'a dyn Fn(&mut Run);
        let waits: [(Waits<'_>, &str); 7] = [
            (
                &|run| {
                    run.select(1);
                    run.edit_amount("7".into());
                },
                "Apply or clear 7 damage for Guard 2 first.",
            ),
            (
                &|run| {
                    run.select(1);
                    run.edit_amount("7".into());
                    run.select(0);
                },
                "Apply or clear 7 damage for Guard 2 first.",
            ),
            (
                &|run| {
                    aim(run);
                    run.target(1, None);
                    run.edit_amount("6".into());
                    run.end_action();
                    assert!(run.unruled(1).is_some());
                },
                "Apply or clear 6 damage for Guard 2 first.",
            ),
            (
                &|run| typed(run, Field::Note, "Fled"),
                "Save or clear the note for Guard 2 first.",
            ),
            (
                &|run| typed(run, Field::Effect, "Bless"),
                "Add or clear the effect for Guard 2 first.",
            ),
            (
                &|run| {
                    linked(run, 1, "11");
                    let sync = CombatSync::simulated_conflict(11, 20, 1);
                    run.syncs.insert(1, sync);
                },
                "Send or settle the D&D Beyond changes for Guard 2 first.",
            ),
            (
                &|run| {
                    let sync = CombatSync::simulated_state(SyncState::Matching, 11, 20, 1);
                    run.syncs.insert(1, sync);
                    run.syncs.get_mut(&1).unwrap().open_rest(true);
                },
                "Take or cancel the rest for Guard 2 first.",
            ),
        ];
        for (wait, why) in waits {
            for redo in [false, true] {
                let mut run = started();
                if redo {
                    run.play(Command::Remove(1));
                    run.undo();
                }
                wait(&mut run);
                // What the sheet waits for: a change to send, or a rest.
                let sheet = |run: &Run| {
                    let sync = run.syncs.get(&1)?;
                    Some((sync.state(), sync.pending_work(), sync.preparing_rest()))
                };
                let words = |run: &Run| {
                    (
                        json(run),
                        run.numbers.clone(),
                        run.typed.clone(),
                        sheet(run),
                    )
                };
                let before = words(&run);
                let why = if redo {
                    run.redo();
                    format!("“remove Guard 2 from the fight” was not redone. {why}")
                } else {
                    run.remove_row(1);
                    why.to_owned()
                };
                assert_eq!(run.error.as_ref(), Some(&why));
                assert!(words(&run) == before, "{why}");
                // The DM ends it, and the same key works again.
                if redo {
                    assert!(run.next_action(true).is_some(), "{why}");
                    run.numbers.clear();
                    run.typed.clear();
                    run.syncs.clear();
                    run.redo();
                    assert!(!run.state().has(1), "{why}");
                }
            }
        }

        // Setup shows no number, so none stops the removal there. It comes back with its creature.
        let mut run = started();
        run.select(1);
        run.edit_amount("7".into());
        run.undo();
        run.remove_row(1);
        assert!(run.error.is_none() && !run.state().has(1));
        run.play(Command::Begin);
        assert_eq!(run.unapplied_note(), None);
        run.undo();
        run.undo();
        run.play(Command::Begin);
        assert_eq!(run.unapplied(1).unwrap(), "7 damage");

        // Undo of an arrival takes its row away too.
        let mut run = started();
        run.play(Command::Join(guard_group("Late", 1), Some(5), Joins::Group));
        linked(&mut run, 3, "11");
        run.syncs
            .insert(3, CombatSync::simulated_conflict(11, 20, 1));
        run.undo();
        let why = "Send or settle the D&D Beyond changes for Guard 4 first.";
        let said = run.error.take().unwrap();
        assert!(said.ends_with(why) && run.state().has(3), "{said}");
        run.syncs.clear();
        run.undo();
        assert_eq!((run.error.take(), run.rows().len()), (None, 3));
    }

    #[test]
    fn a_saved_fight_reopens_as_it_was_and_a_broken_file_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = run();
        run.fixture_row(2).name = "Ka'ar".into();
        let mut sides = splat::content::sides::Sides::default();
        sides.set("Bridge watch", false);
        run.set_sides(sides.clone());
        begin(&mut run);
        run.play(Command::Condition(2, "Lair action at 17".into()));
        run.play(Command::Damage(0, 5));
        run.play(Command::Next);
        run.play(Command::Note(0, "Wait until Bob's turn.".into()));
        run.play(Command::Concentrate(1, "Moonbeam".into()));
        run.play(Command::Damage(1, 40));
        let rules = Initiative {
            grouping: Grouping::BySide,
            roster_ties: true,
            dead_keep_turns: false,
        };
        run.configure_storage(campaign, dir.path(), rules).unwrap();
        let path = run.path().unwrap().to_path_buf();
        let mut reopened = Run::open(&path, campaign).unwrap();
        assert!(reopened.state().sides == sides && reopened.initiative().roster_ties);
        assert_eq!(reopened.initiative().grouping, Grouping::BySide);
        // The log keeps each line byte for byte: Splat's curly marks, the DM's straight ones.
        for line in [
            "Round 1: Guard 2’s turn. Lair action at 17.",
            "Note on Guard 1: Wait until Bob's turn.",
        ] {
            assert!(
                reopened.state().log.iter().any(|seen| seen == line),
                "{line}"
            );
        }
        assert_eq!(
            reopened.step_count(),
            0,
            "the steps end when the run closes"
        );
        let twice = close_and_reopen(&mut reopened, campaign);
        for read in [&reopened, &twice] {
            assert_eq!(json(read), json(&run));
            assert_eq!(read.state().said, ["Lair action at 17"]);
        }
        let external = fs::read(&path).unwrap();
        let mut broken: serde_json::Value = serde_json::from_slice(&external).unwrap();
        assert!(broken.get("plan").is_none() && matches!(reopened.plan, RunPlan::None));
        broken["state"]["order"][1] = broken["state"]["order"][0].clone();
        let broken = serde_json::to_vec(&broken).unwrap();
        fs::write(&path, &broken).unwrap();
        let why = "Saved run state is invalid; its file has not been changed.";
        let file = path.file_name().unwrap().to_string_lossy();
        assert_eq!(
            Run::open(&path, campaign).err(),
            Some(format!("{file}: {why}"))
        );
        let (problems, count) = splat_combat::folder_check::check(dir.path()).unwrap();
        assert!(count == 0 && problems.len() == 1 && problems[0].ends_with(why));
        assert_eq!(fs::read(&path).unwrap(), broken);
    }

    /// Every way a step enters the stack keeps the limit.
    #[test]
    fn the_undo_stack_keeps_its_limit() {
        let mut run = started();
        while run.step_count() < UNDO_LIMIT {
            run.play(Command::Next);
        }
        let second = run.steps[1].id;
        let before = run.row(0).clone();
        run.fixture_row(0).set_hp(Some(1));
        run.choose_sheets(vec![(0, before.clone(), false)]);
        assert_eq!((run.step_count(), run.steps[0].id), (UNDO_LIMIT, second));
        run.undo();
        assert_eq!(run.row(0).hp(), before.hp());
    }

    pub(super) fn stored(run: &mut Run, directory: &Path) -> Uuid {
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, directory, Initiative::default())
            .unwrap();
        campaign
    }

    /// Through the file, as a close and reopen does. Anything only in memory is gone.
    fn close_and_reopen(run: &mut Run, campaign: Uuid) -> Run {
        run.changed();
        run.save().unwrap();
        Run::open(run.path().unwrap(), campaign).unwrap()
    }

    /// Change the saved file behind the run's back, as a vault sync tool would.
    fn run_with_changed_file() -> (tempfile::TempDir, Run, PathBuf, Vec<u8>, Uuid) {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_path_buf();
        let mut other = Run::open(&path, campaign).unwrap();
        other.play(Command::Next);
        other.save().unwrap();
        let external = fs::read(&path).unwrap();
        run.play(Command::Damage(0, 5));
        assert!(run.save().is_err() && run.has_disk_conflict());
        (dir, run, path, external, campaign)
    }

    fn changed_file(path: &Path) -> String {
        let name = path.file_name().unwrap().to_string_lossy();
        format!("{name} changed on disk. Choose how to keep this fight.")
    }

    #[test]
    fn a_run_file_that_changed_outside_is_never_overwritten() {
        // A second sync arrives while the first decision waits. Even a retry of Save
        // must not take that as permission to replace the new participant note.
        let (_dir, mut run, path, _, campaign) = run_with_changed_file();
        let mut other = Run::open(&path, campaign).unwrap();
        other.play(Command::Note(0, "The west gate is open.".into()));
        other.save().unwrap();
        let (outside, here) = (fs::read(&path).unwrap(), json(&run));
        let replace = run.notes()[0].choices[1].1.clone();
        assert!(run.save().is_err());
        assert!(
            run.keep_this_run().is_err(),
            "a second sync needs a new decision"
        );
        run.fix(replace);
        run.autosave();
        assert_eq!(fs::read(&path).unwrap(), outside, "the new note stays");
        assert_eq!(json(&run), here);
        assert!(run.needs_save() && run.has_disk_conflict());
        assert!(run.save_problem().unwrap().contains("changed again"));
        run.undo();
        let [note] = &run.notes()[..] else { panic!() };
        assert!(note.words.contains("was not undone.") && note.words.contains("changed again"));
        run.keep_this_run().unwrap();
        assert_eq!(json(&Run::open(&path, campaign).unwrap()), here);

        // A moved file is no longer the file the DM agreed to replace.
        let (_dir, mut run, path, external, _) = run_with_changed_file();
        let moved = path.with_file_name("Moved fight.json");
        fs::rename(&path, &moved).unwrap();
        assert!(run.keep_this_run().is_err());
        run.autosave();
        assert!(!path.exists() && run.needs_save());
        assert_eq!(fs::read(&moved).unwrap(), external);
        assert_eq!(run.save_fix(), "Save it again");

        let (dir, mut run, path, external, campaign) = run_with_changed_file();
        let changed = changed_file(&path);
        let (state, steps) = (json(&run), run.step_count());
        run.undo();
        assert_eq!((json(&run), run.step_count()), (state.clone(), steps));
        let refused = format!(
            "“5 damage to {}” was not undone. {changed}",
            run.row(0).name
        );
        assert_eq!(run.error, Some(refused));
        run.play(Command::Damage(0, 1));
        assert_eq!(run.error, None, "the next act ends the refusal");
        run.autosave();
        assert_eq!(fs::read(&path).unwrap(), external);
        assert!(run.needs_save() && run.save_problem() == Some(changed));

        // A new file for this fight keeps both.
        let before = run.timeline_fact();
        let mut story = crate::timeline::Book::default();
        story.record_change(None, &before, None, None);
        run.save_as_new_run().unwrap();
        story.record_change(Some(&before), &run.timeline_fact(), None, None);
        assert!(matches!(story.events(), [event] if event.run == Some(run.id)));
        assert!(!run.has_disk_conflict() && !run.needs_save());
        assert_eq!(fs::read(&path).unwrap(), external);
        let copy = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(copy.row(0).hp(), run.row(0).hp());
        assert_ne!(copy.id, Run::open(&path, campaign).unwrap().id);
        assert!(copy.live_info().unwrap().label.starts_with("Copy 1 · "));
        assert_eq!(run.path().unwrap().parent(), Some(dir.path()));

        // The file is still the one the DM saw. Autosave works again.
        let (_dir, mut run, path, _, campaign) = run_with_changed_file();
        run.keep_this_run().unwrap();
        run.play(Command::Damage(0, 1));
        assert_eq!(run.save_state().status().word, "Unsaved");
        run.autosave();
        assert!(!run.needs_save() && run.save_state().status().word == "Saved");
        assert_eq!(json(&Run::open(&path, campaign).unwrap()), json(&run));

        // Other line endings are no change.
        let words = fs::read_to_string(&path).unwrap();
        fs::write(&path, words.replace('\n', "\r\n")).unwrap();
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert_eq!(run.save_problem(), None, "only the line endings changed");

        // The next key in a setup total changes a step that the file holds.
        let mut run = self::run();
        let dir = tempfile::tempdir().unwrap();
        stored(&mut run, dir.path());
        run.play(Command::Initiative(0, Some(1)));
        run.save().unwrap();
        fs::write(run.path().unwrap(), "outside").unwrap();
        run.play(Command::Initiative(0, Some(18)));
        run.autosave();
        assert_eq!(
            run.unsaved_acts(),
            "everything since the last save: initiative for Guard 1"
        );
    }

    /// Undo puts back the file's own bytes: words that Splat did not write, another field
    /// order and no spaces. Redo puts back the bytes that the step wrote.
    #[test]
    fn undo_and_redo_write_the_file_first_and_keep_words_from_outside() {
        let dir = tempfile::tempdir().unwrap();
        let encounter = Uuid::new_v4();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        run.source = encounter;
        run.changed();
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        let read = || fs::read(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&read()).unwrap();
        value["state"]["synced_by"] = "a sync tool".into();
        let foreign = serde_json::to_vec(&value).unwrap();
        fs::write(&path, &foreign).unwrap();
        let mut run = Run::open(&path, campaign).unwrap();
        assert!(!run.needs_save());
        run.play(Command::Damage(0, 2));
        run.save().unwrap();
        let stepped = read();
        for _ in 0..2 {
            run.undo();
            assert_eq!(read(), foreign);
            assert!(!run.needs_save());
            run.redo();
            assert_eq!(read(), stepped);
        }
        // Undo waits while the history cannot keep the words that it takes.
        let config = tempfile::tempdir().unwrap();
        let history = splat_campaign::history::broken(config.path(), dir.path());
        let step = run.next_step(false).unwrap().id;
        let why = run.take_action(step).unwrap();
        assert!(why.contains("history.sqlite"), "{why}");
        assert_eq!(read(), stepped);
        drop(history);
        assert_eq!(run.take_action(step), None);
        assert_eq!(read(), foreign);
        run.redo();
        // A step that rolls: its dice are part of what Redo puts back.
        run.play(Command::Condition(0, "Fire Breath recharge 5-6".into()));
        run.play(Command::Counter(0, 1, Move::Recharge));
        assert_eq!(run.undo_label(), "Undo: Fire Breath spent by Guard 1");
        assert_eq!(run.undo_short(), ["Fire Breath spent", " by Guard 1"]);
        assert_eq!(run.notice, None);
        run.fixture_state().random = Random::controlled([5, 1]);
        run.play(Command::Counter(0, 1, Move::Recharge));
        assert_eq!(
            run.undo_label(),
            "Undo: Fire Breath recharge roll for Guard 1"
        );
        assert_eq!(
            run.undo_short(),
            ["Fire Breath recharge roll", " for Guard 1"]
        );
        assert_eq!(run.notice.as_ref(), Some(run.last_log()));
        assert!(run.last_log().contains("Fire Breath: rolled 5"));
        let rolled = json(&run);
        run.play(Command::Damage(1, 3));
        let both = json(&run);
        run.undo();
        run.undo();
        run.redo();
        assert_eq!(
            json(&run),
            rolled,
            "the steps come back in order, with the dice"
        );
        assert_eq!(json(&Run::open(&path, campaign).unwrap()), rolled);
        run.redo();
        assert_eq!((json(&run), run.redo_label()), (both, None));
        // A roll or a new step since the Undo ends Redo: the older state would drop its line.
        run.undo();
        run.roll_dice("1d1+3").unwrap();
        assert_eq!(run.redo_label(), None);
        run.undo();
        run.play(Command::Damage(1, 1));
        assert_eq!(run.redo_label(), None);
        // A change with no step of its own stays through an Undo of the step before it.
        assert!(run.follow_prep(encounter, "The bridge is out."));
        run.save().unwrap();
        run.undo();
        let reopened = Run::open(&path, campaign).unwrap();
        assert!(reopened.setup_details.contains("The bridge is out."));
        assert_eq!(json(&reopened), json(&run));
        // A file that changed on disk refuses Redo, and nothing changes.
        fs::write(&path, b"outside").unwrap();
        run.redo();
        assert_eq!(json(&run), json(&reopened));
        let refused = format!(
            "“1 damage to Guard 2” was not redone. {}",
            changed_file(&path)
        );
        assert_eq!(run.error, Some(refused));
        assert_eq!(read(), b"outside");
    }

    #[test]
    fn a_planned_groups_undo_puts_back_the_file_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_path_buf();
        let undo = |run: &mut Run| {
            let act = run.added.of("plan").expect("the add's result").id;
            crate::design::acts::undo(run, |run| &mut run.added, act);
        };
        let (saved, roster) = (fs::read(&path).unwrap(), run.rows().len());
        fs::write(&path, b"outside").unwrap();
        assert!(run.join_from_plan(guard_group("Reserve", 2)).is_err());
        assert_eq!((run.rows().len(), run.step_count()), (roster, 4));
        assert!(run.added.is_empty(), "no result says Added");
        assert_eq!(fs::read(&path).unwrap(), b"outside");

        fs::write(&path, &saved).unwrap();
        run.join_from_plan(guard_group("Reserve", 2)).unwrap();
        let added = fs::read(&path).unwrap();
        assert_eq!(Run::open(&path, campaign).unwrap().rows().len(), roster + 2);
        fs::write(&path, b"outside").unwrap();
        undo(&mut run);
        let refused = run.added.of("plan").unwrap().refused.clone().unwrap();
        assert!(refused.ends_with(&changed_file(&path)), "{refused}");
        assert_eq!(run.rows().len(), roster + 2);
        fs::write(&path, added).unwrap();
        undo(&mut run);
        assert_eq!(
            (fs::read(&path).unwrap(), run.rows().len()),
            (saved, roster)
        );

        // A later step ends the result.
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        run.play(Command::Damage(0, 1));
        assert!(run.added.is_empty());

        // The plan can add a namesake without opening the group's panel.
        let mut plan = started();
        let groups = ["North", "South"].map(|folder| {
            let mut group = guard_group("Reserve", 1);
            Arc::make_mut(&mut group).path = format!("{folder}/Reserve.md");
            group
        });
        plan.groups = Some(Arc::new(groups.to_vec()));
        plan.join_from_plan(groups[1].clone()).unwrap();
        assert_eq!(plan.undo_label(), "Undo: add Reserve · South");
        plan.undo();
        assert_eq!(
            plan.redo_label().as_deref(),
            Some("Redo: add Reserve · South")
        );
    }

    #[test]
    fn a_run_file_that_does_not_read_stays_and_blocks_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap();
        let whole = fs::read(path).unwrap();
        let mut no_definition: serde_json::Value = serde_json::from_slice(&whole).unwrap();
        let row = &mut no_definition["state"]["participants"][0];
        row.as_object_mut().unwrap().remove("definition").unwrap();
        let text = String::from_utf8(whole.clone()).unwrap();
        for (bytes, why) in [
            (whole[..whole.len() - 10].to_vec(), ""),
            (serde_json::to_vec(&no_definition).unwrap(), "definition"),
            (
                text.replace("\"splat_schema\": 2", "\"splat_schema\": 1")
                    .into_bytes(),
                "splat_schema must be 2",
            ),
        ] {
            fs::write(path, &bytes).unwrap();
            let error = Run::open(path, campaign).err().unwrap();
            assert!(error.contains(why), "{error}");
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        // Another campaign's run, no run at all, and a file the system does not give.
        fs::write(path, &whole).unwrap();
        let mine = stored(&mut started(), dir.path());
        fs::write(dir.path().join("initiative-backup.json"), "{}").unwrap();
        fs::create_dir(dir.path().join("folder.json")).unwrap();
        let folder = Run::list(dir.path(), mine).unwrap();
        assert_eq!(folder.runs.len(), 1);
        let unread: BTreeSet<_> = folder
            .unread
            .iter()
            .map(|file| file.words.to_string())
            .collect();
        let other = path.file_name().unwrap().to_str().unwrap();
        let words = ["folder.json", "initiative-backup.json", other].map(|name| {
            format!("Splat cannot read {name} in the run folder. It can hold an unfinished fight.")
        });
        assert_eq!(unread, words.into());
    }

    #[test]
    fn the_last_closed_run_is_first_and_a_copy_keeps_its_name_and_number() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let (first, original) = (run.id, run.path().unwrap().to_path_buf());
        fs::write(
            &original,
            [fs::read(&original).unwrap().as_slice(), b"\n"].concat(),
        )
        .unwrap();
        run.play(Command::Damage(0, 1));
        run.save_as_new_run().unwrap();
        run.close_run().unwrap();
        let rows = || Run::list(dir.path(), campaign).unwrap().runs;
        let copies = rows();
        assert_eq!(copies[0].id, Some(run.id));
        assert_eq!(copies[0].encounter, "Ambush");
        let label = &copies[0].label;
        assert!(label.starts_with("Copy 1 · Round ") && label.contains(" · Last: "));
        assert!(copies[1].id == Some(first) && copies[1].label.starts_with("Changed on disk · "));
        let mut old = Run::open(&original, campaign).unwrap();
        assert_eq!(
            rows()[0].id,
            Some(run.id),
            "an open run does not take first place"
        );
        old.close_run().unwrap();
        assert_eq!(rows()[0].id, Some(first));
        old.save_as_new_run().unwrap();
        assert!(old.live_info().unwrap().label.starts_with("Copy 2 · "));

        // The outcome can look exactly like a round in a saved row.
        run.play(Command::End("Round 5 · Party won".into()));
        run.save().unwrap();
        let row = rows()
            .into_iter()
            .find(|row| row.id == Some(run.id))
            .unwrap();
        assert_eq!(row.standing, Standing::Ended);
        assert!(row.label.contains("Round 5 · Party won · Ended · Round 1"));
        assert_eq!(row.state_words(true), "Ended · Round 1");
        assert_eq!(state_words(0, true, false), "Setup · Paused");
    }

    #[test]
    fn a_deleted_run_comes_back_as_it_was() {
        use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_path_buf();
        let before = fs::read(&path).unwrap();
        let time = || fs::metadata(&path).unwrap().modified().unwrap();
        let saved_at = time();
        let rows = || Run::list(dir.path(), campaign).unwrap().runs;
        let data = tempfile::tempdir().unwrap();
        let trashed = data
            .path()
            .join("Trash/files")
            .join(path.file_name().unwrap());
        for trash in [true, false] {
            set_test_trash(TestTrash {
                data: trash.then(|| data.path().to_owned()),
                top: None,
            });
            let row = &rows()[0];
            let plan = DeletedRun::plan(row).unwrap();
            assert_eq!(plan.needs_confirmation(), !trash);
            if !trash {
                assert!(DeletedRun::delete(row, &plan).is_err(), "no answer yet");
            }
            let deleted = DeletedRun::delete(row, &plan.confirmed()).unwrap();
            assert!(rows().is_empty());
            assert_eq!(fs::read(&trashed).ok(), trash.then(|| before.clone()));
            deleted.restore().unwrap();
            assert_eq!((&fs::read(&path).unwrap(), time()), (&before, saved_at));
            assert!(!trashed.exists(), "Undo clears the Trash copy");
            assert!(deleted.restore().is_err(), "a file now in its place stays");
        }
        // The delete checks the file against the row that the list drew.
        let listed = rows();
        let plan = DeletedRun::plan(&listed[0]).unwrap().confirmed();
        fs::write(&path, b"A synced line").unwrap();
        assert!(DeletedRun::delete(&listed[0], &plan).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"A synced line");
    }

    pub(super) fn linked(run: &mut Run, index: usize, character: &str) {
        let external =
            format!("{{provider: dndbeyond, campaign_id: '1', character_id: '{character}'}}");
        let external = serde_yaml_ng::from_str(&external).unwrap();
        let definition = Arc::make_mut(&mut run.fixture_row(index).definition);
        definition.fields.insert("splat_external".into(), external);
    }

    fn test_login(epoch: u64) -> crate::auth::Login {
        let hour = Duration::from_secs(3600);
        crate::auth::Login::new(epoch, crate::auth::Credentials::for_test(hour, hour))
    }

    fn connected_tick(run: &mut Run) {
        run.tick_sync(&StateContext::new(), Some(&test_login(1)), Some("1"));
    }

    fn offline_tick(run: &mut Run) {
        run.tick_sync(&StateContext::new(), None, Some("1"));
    }

    fn read_sheet(run: &mut Run, max: i64, damage: i64) {
        let sync = run.syncs.get_mut(&0).unwrap();
        sync.simulate_read(11, max, damage);
        connected_tick(run);
    }

    fn reconnect(run: &mut Run) {
        run.syncs.get_mut(&0).unwrap().start();
        connected_tick(run);
    }

    fn first_sync(run: &mut Run, max: i64, damage: i64) {
        run.syncs.entry(0).or_default();
        reconnect(run);
        read_sheet(run, max, damage);
    }

    /// A linked participant with sync on, showing a sheet with this much damage taken. Its
    /// maximum is the test creature's.
    fn matched_with_sheet(damage: i64) -> (Run, String, i64) {
        let mut run = started();
        linked(&mut run, 0, "11");
        let (max, name) = (run.row(0).max_hp.unwrap(), run.row(0).name.clone());
        first_sync(&mut run, max, damage);
        run.notice = None;
        run.steps.clear();
        (run, name, max)
    }

    #[test]
    fn close_waits_in_every_phase_while_sync_has_not_finished() {
        let ended = Phase::Ended {
            outcome: "Won".into(),
        };
        for phase in [Phase::Setup, Phase::Running, ended] {
            let dir = tempfile::tempdir().unwrap();
            let mut run = started();
            run.fixture_state().phase = phase;
            stored(&mut run, dir.path());
            linked(&mut run, 0, "11");
            run.syncs
                .insert(0, CombatSync::simulated_conflict(1, 10, 1));
            assert_eq!(run.close_run().unwrap_err(), CLOSE_BLOCKED);
            assert_eq!(run.error.as_deref(), Some(CLOSE_BLOCKED));
            let resting = || {
                let mut sync = CombatSync::simulated_state(SyncState::Matching, 11, 10, 1);
                sync.open_rest(true);
                sync.take_rest().unwrap();
                sync
            };
            run.syncs.insert(0, resting());
            connected_tick(&mut run);
            assert_eq!(run.close_block(), Some(CLOSE_BLOCKED));
            run.toggle_party_sync();
            let review = run.stopping().expect("review the action before stopping");
            assert!(review[0].contains("long rest"));
            run.answer_stop(true);
            if run.ended() {
                run.syncs.insert(0, resting());
                connected_tick(&mut run);
                run.syncs.get_mut(&0).unwrap().simulate_lost_action();
                connected_tick(&mut run);
                assert!(run.syncs()[&0].failed_action(), "the failed rest stays");
            }
            assert!(run.close_run().is_ok());
        }
    }

    #[test]
    fn a_run_that_keeps_the_party_synced_starts_by_itself_and_respects_a_stop() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "22");
        run.keep_party_synced();
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        assert!(run.keep_party_synced, "it is saved");
        let ctx = StateContext::new();
        offline_tick(&mut run);
        run.tick_sync(&ctx, Some(&test_login(1)), Some("another campaign"));
        assert!(
            run.syncs().is_empty(),
            "only this campaign's players, with a connection"
        );
        let states = |run: &Run| {
            let syncs = run.syncs().iter();
            syncs
                .map(|(row, sync)| (*row, sync.state()))
                .collect::<Vec<_>>()
        };
        let reading = [(0, SyncState::FirstRead), (1, SyncState::FirstRead)];
        connected_tick(&mut run);
        assert_eq!(states(&run), reading);
        offline_tick(&mut run);
        assert!(run.syncs().values().all(|sync| sync.session_lost()) && run.sync_stopped());
        run.tick_sync(&ctx, Some(&test_login(2)), Some("1"));
        assert!(
            run.syncs()
                .values()
                .all(|sync| sync.enabled && !sync.session_lost())
        );
        // A stop while disconnected still applies after reconnecting.
        offline_tick(&mut run);
        run.toggle_party_sync();
        assert!(!run.keep_party_synced);
        run.tick_sync(&ctx, Some(&test_login(3)), Some("1"));
        assert!(run.syncs().values().all(|sync| !sync.enabled));
        // Start keeps a sync that already runs, and its conflict.
        let conflict = CombatSync::simulated_conflict(11, 10, 1);
        run.syncs.insert(0, conflict);
        run.toggle_party_sync();
        assert_eq!(run.syncs()[&0].state(), SyncState::Conflict);
        assert!(run.syncs()[&1].enabled);
        linked(&mut run, 1, "11");
        connected_tick(&mut run);
        assert!(run.syncs()[&0].enabled && !run.syncs()[&1].enabled);
    }

    #[test]
    fn a_finished_run_keeps_its_results_and_the_next_read_is_no_step() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        run.keep_party_synced();
        for back in [Command::Continue, Command::Next] {
            run.play(Command::End("Won".into()));
            connected_tick(&mut run);
            assert!(run.syncs().is_empty(), "no read can change the result");
            match back {
                Command::Continue => run.play(back),
                _ => run.undo(),
            }
            connected_tick(&mut run);
            assert!(run.syncs()[&0].enabled && !run.pending_sync());
            read_sheet(&mut run, max, 5);
        }
        run.play(Command::End("Won".into()));
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        run.run_command(Command::Continue);
        first_sync(&mut run, max, 9);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.undo_label(), "Undo: continue fight");
        run.undo();
        assert!(
            run.ended() && run.row(0).hp() == Some(max - 9),
            "a fact, not a step"
        );
    }

    #[test]
    fn a_read_only_sheet_leaves_the_runs_value_alone_at_a_first_read() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let sheet = serde_json::json!({
            "id": 11,
            "inspiration": true,
            "removedHitPoints": 3,
            "temporaryHitPoints": 3,
            "deathSaves": {"successCount": 1, "failCount": 0},
            "conditions": [{"id": 11, "level": null}],
        });
        let reading = || {
            let mut sync = CombatSync::default();
            sync.enabled = true;
            sync.simulate_sheet(11, 20, &sheet);
            sync
        };
        run.fixture_row(0).combat_values = reading().values().clone();
        run.fixture_row(0).set_hp(Some(10));
        run.syncs.insert(0, reading());
        connected_tick(&mut run);
        assert_eq!(run.syncs()[&0].state(), SyncState::ReadOnly);
        assert_eq!(run.row(0).hp(), Some(10));
        run.spend_inspiration(0);
        assert!(run.spent_inspiration.contains(&run.row(0).key));
        assert!(
            !run.pending_sync(),
            "a read-only sheet has no write to finish"
        );
        assert!(run.sync_loss().is_none() && run.closes_without_asking());
        // Its HP waits for nothing after the sign-in is lost, so it does not hold the fight.
        run.keep_party_synced();
        offline_tick(&mut run);
        assert_eq!(run.unsent_names(), [""; 0]);
        assert!(run.closes_without_asking());

        // A restart without a sign-in keeps the last read for this sheet.
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        offline_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(10));
        assert!(
            run.closes_without_asking(),
            "a read-only sheet after restart"
        );
        assert!(run.live_info().unwrap().unsent.is_empty());
        // A later read can give the DM permission to edit this very sheet.
        first_sync(&mut run, 20, 10);
        run.play(Command::Damage(0, 1));
        let mut run = close_and_reopen(&mut run, campaign);
        offline_tick(&mut run);
        assert_eq!(run.unsent_names(), [run.row(0).shown_name()]);
        assert!(!run.closes_without_asking());

        // A pause names each hurt player one time.
        let mut run = started();
        for (row, character) in [(0, 11), (1, 12)] {
            linked(&mut run, row, &character.to_string());
            let mut sync = CombatSync::default();
            sync.enabled = true;
            sync.simulate_read(character, run.row(row).max_hp.unwrap(), 0);
            run.syncs.insert(row, sync);
        }
        run.keep_party_synced();
        connected_tick(&mut run);
        for row in [0, 1] {
            run.play(Command::Damage(row, 3));
        }
        offline_tick(&mut run);
        let names = [0, 1].map(|row| run.row(row).shown_name());
        assert_eq!(run.unsent_names(), names);
    }

    fn conflicts(run: &Run) -> Vec<String> {
        run.syncs()[&0]
            .conflict_keys()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// The DM's number stands, and they choose, whatever ended the sync and however the run
    /// came back. A sheet that did not change, or that has the same number, asks nothing.
    #[test]
    fn a_change_that_the_sheet_never_got_waits_for_the_dm() {
        #[derive(Clone, Copy, Debug)]
        enum Way {
            Offline,
            StoppedByHand,
            Unsent,
            Restarted,
            BeforeTheFirstRead,
        }
        use Way::*;
        for way in [
            Offline,
            StoppedByHand,
            Unsent,
            Restarted,
            BeforeTheFirstRead,
        ] {
            for reopened in [false, true] {
                // The damage in the fight, the damage on the sheet at the next read, and what
                // is left of the maximum with or without a conflict.
                for (hit, sheet, left, conflict) in [
                    (4, 5, 9, true),
                    (4, 2, 9, true),
                    (4, 9, 9, false),
                    (0, 8, 8, false),
                ] {
                    let case = format!("{way:?}, reopened {reopened}, {hit} and {sheet}");
                    let dir = tempfile::tempdir().unwrap();
                    let (mut run, name, max) = matched_with_sheet(5);
                    if matches!(way, BeforeTheFirstRead) {
                        run.syncs.clear();
                        run.sync_shadows.clear();
                        run.fixture_row(0).combat_values.clear();
                        let row = run.fixture_row(0);
                        row.started = SheetShadow::of(row);
                    }
                    let campaign = stored(&mut run, dir.path());
                    match way {
                        Offline => offline_tick(&mut run),
                        StoppedByHand => {
                            run.syncs.get_mut(&0).unwrap().stop();
                            connected_tick(&mut run);
                        }
                        Restarted => {
                            run.syncs.clear();
                            run.keep_party_synced();
                            offline_tick(&mut run);
                        }
                        Unsent | BeforeTheFirstRead => {}
                    }
                    if hit > 0 {
                        run.play(Command::Damage(0, hit));
                    }
                    if matches!(way, Unsent) {
                        connected_tick(&mut run);
                        let confirmed = &run.row(0).combat_values["hp"]["removedHitPoints"];
                        assert_eq!(confirmed, 5, "never the unsent 9");
                    }
                    offline_tick(&mut run);
                    if matches!(way, Restarted) {
                        let expected = (hit > 0).then(|| name.clone());
                        let unsent = run.live_info().unwrap().unsent;
                        assert_eq!(unsent, Vec::from_iter(expected), "{case}");
                        assert_eq!(
                            run.closes_without_asking(),
                            hit == 0,
                            "{case}: a pause asks"
                        );
                    }
                    if hit > 0 && !matches!(way, Restarted | BeforeTheFirstRead) {
                        assert_eq!(run.stranded_names(), [name], "{case}");
                        assert!(run.pending_sync() && run.close_block().is_none(), "{case}");
                    }
                    if reopened {
                        run = close_and_reopen(&mut run, campaign);
                    }
                    if hit > 0 && matches!(way, Restarted) {
                        let refused = run.apply(Command::Remove(0)).unwrap_err();
                        assert!(refused.starts_with("Send or settle"), "{case}: {refused}");
                    }
                    let steps = run.step_count();
                    first_sync(&mut run, max, sheet);
                    assert_eq!(run.row(0).hp(), Some(max - left), "{case}");
                    let expected: &[&str] = if conflict { &["hp"] } else { &[] };
                    assert_eq!(conflicts(&run), expected, "{case}");
                    assert_eq!(run.step_count(), steps, "{case}: the steps stay");
                    assert_eq!(run.close_block().is_some(), conflict, "{case}");
                    if conflict {
                        // It is found again after an app close or a crash.
                        let mut run = close_and_reopen(&mut run, campaign);
                        first_sync(&mut run, max, sheet);
                        assert_eq!(conflicts(&run), ["hp"], "{case}");
                    }
                }
            }
        }
    }

    /// The sheet has another maximum than the fight. The missing HP is what the DM saw.
    #[test]
    fn a_held_change_counts_from_the_maximum_of_the_fight() {
        let (mut run, _, max) = matched_with_sheet(5);
        offline_tick(&mut run);
        run.play(Command::Damage(0, 4));
        first_sync(&mut run, max + 10, 5);
        assert_eq!(conflicts(&run), ["hp"]);
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 9);
    }

    #[test]
    fn a_conflict_choice_is_a_named_undo_step() {
        let conflict = || {
            let (mut run, _, max) = matched_with_sheet(5);
            offline_tick(&mut run);
            run.play(Command::Damage(0, 4));
            run.play(Command::Next);
            first_sync(&mut run, max, 2);
            (run, max)
        };
        let (mut run, max) = conflict();
        run.syncs.get_mut(&0).unwrap().use_remote("hp");
        connected_tick(&mut run);
        assert!(run.row(0).hp() == Some(max - 2) && !run.syncs()[&0].dirty());
        assert_eq!(
            run.undo_label(),
            format!("Undo: D&D Beyond values for {}", run.row(0).name)
        );
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 9);
        assert_eq!(
            run.undo_label(),
            "Undo: next turn",
            "the step before it stays"
        );
        // Keep Splat's values: the number goes out as an ordinary edit.
        let (mut run, max) = conflict();
        run.syncs.get_mut(&0).unwrap().keep_local("hp");
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 9));
        assert_eq!(run.sync_word(0), Some(SyncState::Pending));
        // An edit in the sync panel is a step too, and no change of the sheet.
        let (mut run, _, max) = matched_with_sheet(5);
        let steps = run.step_count();
        let hp = serde_json::json!({"removedHitPoints": 8, "temporaryHitPoints": 0});
        run.syncs.get_mut(&0).unwrap().set_group("hp", hp);
        connected_tick(&mut run);
        assert_eq!((run.step_count(), &run.notice), (steps + 1, &None));
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.row(0).hp(), Some(max - 5));
        // One tick can bring the choices, or the sheets, of two characters.
        run.choose_sheets([0, 1].map(|row| (row, run.row(row).clone(), false)).into());
        let label = "Undo: D&D Beyond values for 2 characters";
        assert_eq!(run.undo_label(), label);
        run.note_sheets(&[("A".into(), "x".into()), ("B".into(), "y".into())], 0);
        let both = "A’s sheet changed: x. B’s sheet changed: y.";
        assert_eq!(run.notice.as_deref(), Some(both));
    }

    /// Act 1, act 2 on the same value, then Undo: never an older sheet's value.
    #[test]
    fn a_sheet_update_ends_the_steps_that_touched_its_row() {
        let (mut run, _, max) = matched_with_sheet(5);
        for row in [0, 0, 0, 1] {
            run.play(Command::Damage(row, 1));
        }
        let hit = run.last_log().clone();
        let hp = health(&run, 1);
        for _ in 0..4 {
            run.undo();
        }
        let at = run.log_len();
        read_sheet(&mut run, max, 8);
        run.redo();
        assert_eq!(run.row(0).hp(), Some(max - 8));
        assert_eq!(health(&run, 1), hp);
        assert_eq!(run.state().log[at], hit);
        assert!(run.redo_label().is_none());

        let dir = tempfile::tempdir().unwrap();
        let (mut run, name, max) = matched_with_sheet(5);
        run.play(Command::Damage(1, 1));
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 9);
        run.play(Command::Damage(2, 1));
        read_sheet(&mut run, max, 12);
        assert_eq!(run.row(0).hp(), Some(max - 12));
        let others = ["1 damage to Guard 2", "1 damage to Guard 3"];
        assert_eq!(step_labels(&run), others, "whatever came between");
        let notice = run.notice.clone().unwrap();
        let change = format!("HP {} → {}", max - 9, max - 12);
        assert!(
            notice.contains(&change) && notice.contains(&name),
            "{notice}"
        );
        assert!(run.state().log.iter().any(|line| line.contains(&change)));
        run.play(Command::Damage(1, 1));
        assert!(run.notice.is_none(), "the Log keeps it after a new action");
        while run.step_count() > 0 {
            run.undo();
            assert_eq!(run.row(0).hp(), Some(max - 12));
        }
        assert_eq!(health(&run, 1), (Some(17), 3));
        let ours = |line: &String| line.starts_with("4 damage to");
        assert_eq!(run.state().log.iter().filter(|line| ours(line)).count(), 1);
        // A step on two rows, and a turn that counted down on the row, end as a whole. What
        // they did to the others stays, with no older Undo to take back a part of it.
        run.play(Command::Condition(0, "Bless 3 rounds".into()));
        run.play(Command::Damage(1, 5));
        run.play(Command::Note(2, "Older".into()));
        let both = vec![Command::Damage(0, 1), Command::Damage(1, 2)];
        run.play(Command::Several(both));
        run.play(Command::Next);
        run.play(Command::Damage(1, 1));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 13);
        read_sheet(&mut run, max, 12);
        assert_eq!(
            step_labels(&run),
            ["note on Guard 3", "1 damage to Guard 2"]
        );
        let turn = (run.state().round, run.current());
        run.undo();
        run.undo();
        assert_eq!(
            (health(&run, 0), health(&run, 1)),
            ((Some(max - 12), 0), (Some(13), 0))
        );
        assert_eq!((run.state().round, run.current()), turn);
        // The Log keeps the order of what stays: the ended note, then the roll.
        run.play(Command::Note(2, "Erase me".into()));
        run.play(Command::Note(0, "Keep me".into()));
        run.roll_dice("1d6").unwrap();
        let mut log = run.state().log.clone();
        log.retain(|line| !line.contains("Erase me"));
        read_sheet(&mut run, max, 13);
        read_sheet(&mut run, max, 12);
        run.undo();
        assert_eq!(run.state().log[..log.len()], log);
        run.redo();
        run.undo();
        assert_eq!(run.state().log[..log.len()], log);
        // Undo with sync on goes out as an ordinary edit, and after a stop it keeps what the
        // sheet confirmed.
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 12);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 16);
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.undo();
        assert_eq!(run.row(0).combat_values["hp"]["removedHitPoints"], 16);
        let mut run = close_and_reopen(&mut run, campaign);
        first_sync(&mut run, max, 16);
        assert_eq!(
            (run.row(0).hp(), conflicts(&run)),
            (Some(max - 12), vec!["hp".into()])
        );
    }

    /// A sheet update ends a step of the turns together with the older ones, so Undo and Redo
    /// give only turns that stood.
    #[test]
    fn undo_and_redo_give_turns_that_stood_also_after_a_sheet_update() {
        let mut seed = 73_294_799_u64;
        let mut pick = |count: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as usize % count
        };
        let turns = |run: &Run| {
            let state = run.state();
            let rows = run.rows().iter();
            let places: Vec<_> = rows
                .map(|row| (row.initiative, row.present, row.takes_turns()))
                .collect();
            (state.round, run.current(), state.order.clone(), places)
        };
        let mut undone = 0;
        for walk in 0..200 {
            let (mut run, _, max) = matched_with_sheet(4);
            run.initiative.roster_ties = walk % 2 == 0;
            let (mut stood, mut trace) = (vec![turns(&run)], Vec::new());
            for turn in 0..24 {
                let rows = run.rows().len();
                let (row, total) = (pick(rows), 10 + 5 * pick(4) as i64);
                let act = pick(13);
                trace.push((act, row, total));
                // A removed row can only come back. Row 0 has the sheet.
                if act > 7 && (row == 0 && act > 9 || !run.state().order.contains(&row)) {
                    continue;
                }
                let was = run.state().order[run.state().cursor];
                run.set_key_row(run.state().order[pick(run.state().order.len())]);
                match act {
                    0 | 1 => read_sheet(&mut run, max, 5 + turn % 2),
                    2 => run.undo(),
                    3 if rows < 8 => {
                        run.add_group(guard_group("Late", 1), Some(total)).unwrap();
                        if let Some((first, other)) = run.arrival_tie(rows) {
                            stood.push(turns(&run));
                            run.play(Command::MoveArrivalBefore(first, other));
                        }
                    }
                    // With nobody present there is no next turn.
                    4 | 5 if run.apply(Command::Next).is_err() => continue,
                    4 | 5 => {}
                    6 | 7 => run.play(Command::Presence(row, !run.row(row).present)),
                    10 | 11 if run.row(row).hp() == Some(0) => run.play(Command::Heal(row, 5)),
                    10 | 11 => run.play(Command::Damage(row, 99)),
                    12 if run.apply(Command::Remove(row)).is_err() => continue,
                    12 => {}
                    _ => run.play(Command::Initiative(row, Some(total))),
                }
                let turn = run.state().order[run.state().cursor];
                let fair = run.row(turn).present || run.state().no_turns().is_some();
                let here = |row: &usize| run.state().order.contains(row);
                assert!(fair && here(&run.page.selected), "{trace:?}");
                assert!(here(&run.key_row()), "{trace:?}");
                // Only a creature that dies on its own turn has a turn at 0 HP.
                let acts = |row| was == row || run.row(row).takes_turns();
                assert!(act == 2 || run.current().is_none_or(acts), "{trace:?}");
                assert!(run.page.also.iter().all(here), "{trace:?}");
                if act > 2 {
                    let before = stood.last().cloned();
                    stood.push(turns(&run));
                    run.undo();
                    assert_eq!(Some(turns(&run)), before, "{trace:?}");
                    run.redo();
                    undone += 1;
                }
                assert!(stood.contains(&turns(&run)), "{trace:?}");
                stood.push(turns(&run));
            }
            let steps = run.step_count();
            for back in 0..2 * steps {
                let act = if back < steps { Run::undo } else { Run::redo };
                act(&mut run);
                assert!(stood.contains(&turns(&run)), "{trace:?}");
            }
        }
        assert!(undone > 1_000);
        // The start ends with all before it: a row marked absent for want of a total does not
        // come back into the fight.
        let mut setup = super::tests::run();
        linked(&mut setup, 0, "11");
        let max = setup.row(0).max_hp.unwrap();
        first_sync(&mut setup, max, 5);
        setup.play(Command::Presence(2, false));
        for (row, total) in [(0, 20), (1, 15)] {
            setup.play(Command::Initiative(row, Some(total)));
        }
        setup.play(Command::Begin);
        next_turns(&mut setup, 1);
        setup.play(Command::Initiative(0, Some(12)));
        read_sheet(&mut setup, max, 6);
        assert_eq!(step_labels(&setup), [""; 0]);
        // Rows that joined with a turn that a sheet ended stay, and so does their turn.
        let (mut run, _, max) = matched_with_sheet(4);
        run.play(Command::Condition(0, "Bless 3 rounds".into()));
        run.play(Command::Damage(2, 1));
        run.add_group(guard_group("Wave", 1), Some(18)).unwrap();
        run.play(Command::Next);
        read_sheet(&mut run, max, 5);
        assert_eq!(step_labels(&run), ["1 damage to Guard 3"]);
        run.undo();
        assert_eq!((run.current(), run.participant_count()), (Some(3), 4));
    }

    /// A sheet given in full. Poisoned is id 11, Prone is id 12, in D&D Beyond's own fields.
    fn sheet(damage: i64, conditions: &[u64]) -> serde_json::Value {
        let conditions = conditions.iter().map(|id| serde_json::json!({"id": id}));
        serde_json::json!({
            "id": 11, "canEdit": true, "removedHitPoints": damage, "temporaryHitPoints": 0,
            "deathSaves": {"successCount": 0, "failCount": 0},
            "conditions": conditions.collect::<Vec<_>>(),
            "spellSlots": [{"level": 1, "used": 1}],
        })
    }

    fn read_full_sheet(run: &mut Run, sheet: &serde_json::Value) {
        let max = run.row(0).max_hp.unwrap();
        let sync = run.syncs.get_mut(&0).unwrap();
        sync.simulate_sheet(11, max, sheet);
        connected_tick(run);
    }

    fn matched_with_conditions(conditions: &[u64]) -> Run {
        let mut run = started();
        linked(&mut run, 0, "11");
        run.syncs.entry(0).or_default();
        reconnect(&mut run);
        read_full_sheet(&mut run, &sheet(5, conditions));
        run.notice = None;
        run
    }

    #[test]
    fn a_condition_recorded_while_sync_was_off_waits_for_the_dm() {
        for (on_sheet, command, left) in [
            (
                &[][..],
                Command::Condition(0, "Prone".into()),
                &["Prone"][..],
            ),
            (&[11][..], Command::RemoveCondition(0, 0), &[][..]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut run = matched_with_conditions(on_sheet);
            let campaign = stored(&mut run, dir.path());
            offline_tick(&mut run);
            run.play(command);
            offline_tick(&mut run);
            assert!(!run.stranded_names().is_empty());
            let mut run = close_and_reopen(&mut run, campaign);
            run.syncs.entry(0).or_default();
            reconnect(&mut run);
            read_full_sheet(&mut run, &sheet(5, on_sheet));
            assert_eq!(run.row(0).conditions, left);
            assert_eq!(conflicts(&run), ["conditions"]);
        }
    }

    #[test]
    fn a_sheet_update_says_what_changed_and_keeps_a_conditions_time() {
        let mut run = matched_with_conditions(&[11]);
        let update = |run: &mut Run, conditions: &[u64]| {
            let mut update = sheet(5, conditions);
            update["temporaryHitPoints"] = 4.into();
            read_full_sheet(run, &update);
            run.notice.clone().unwrap()
        };
        let notice = update(&mut run, &[12]);
        for words in ["Poisoned removed", "Prone added", "temp HP 0 → 4"] {
            assert!(notice.contains(words), "{notice}");
        }
        run.play(Command::Condition(0, "Prone 7 rounds".into()));
        update(&mut run, &[12, 5]);
        assert_eq!(run.row(0).conditions, ["Frightened", "Prone 7"]);
        let notice = update(&mut run, &[5]);
        assert!(notice.contains("Prone removed"), "{notice}");
        assert_eq!(run.row(0).conditions, ["Frightened"]);
        run.play(Command::Concentration(0, true));
        let max = run.row(0).max_hp.unwrap();
        read_full_sheet(&mut run, &sheet(max, &[5]));
        let notice = run.notice.clone().unwrap();
        assert!(
            notice.contains("→ 0") && notice.contains("concentration ends"),
            "{notice}"
        );
        // Marked again at 0 HP: a sheet that says 0 again changes nothing.
        run.play(Command::Concentration(0, true));
        read_full_sheet(&mut run, &sheet(max, &[5]));
        assert!(run.row(0).concentrates());
        let p = run.fixture_row(0);
        p.conditions = vec![Condition::read("Exhaustion (2) 10 rounds")];
        let values = BTreeMap::from([("conditions".into(), serde_json::json!({"4": 3}))]);
        apply_sheet_values(p, &values, None);
        assert_eq!(p.conditions, ["Exhaustion (3) 10"]);
        // A sheet that brings a character up from 0 HP starts their death saves over, even
        // while it still holds the old ones; at 0 HP its saves stand.
        let max = p.max_hp.unwrap();
        for (removed, expected) in [(max, (0, 1, 2)), (5, (max - 5, 0, 0)), (5, (max - 5, 0, 0))] {
            let values = BTreeMap::from([
                (
                    "hp".into(),
                    serde_json::json!({"removedHitPoints": removed}),
                ),
                (
                    "death".into(),
                    serde_json::json!({"successCount": 1, "failCount": 2}),
                ),
            ]);
            apply_sheet_values(p, &values, Some(max));
            assert_eq!((p.hp().unwrap(), p.successes, p.failures), expected);
        }
    }

    #[test]
    fn a_spell_slot_that_was_not_sent_asks_before_the_run_closes() {
        let mut run = matched_with_conditions(&[]);
        let mut slots = run.syncs()[&0].values()["slots"].clone();
        slots["level1"] = 2.into();
        run.syncs.get_mut(&0).unwrap().set_group("slots", slots);
        let mut read_only = sheet(5, &[]);
        read_only["canEdit"] = false.into();
        let steps: [&dyn Fn(&mut Run); 4] = [
            &offline_tick,
            &reconnect,
            &|run| read_full_sheet(run, &sheet(5, &[])),
            &|run| read_full_sheet(run, &read_only),
        ];
        for step in steps {
            assert!(run.sync_loss().is_some() && !run.closes_without_asking());
            step(&mut run);
        }
        let refused = run.apply(Command::Remove(0)).unwrap_err();
        assert!(refused.contains("Send or settle the D&D Beyond changes"));
        assert_eq!(run.syncs()[&0].values()["slots"]["level1"], 2);
        assert!(run.sync_loss().is_some());

        // One who leaves takes the HP of this fight to the next one.
        run.syncs.clear();
        let party = |run: &Run| splat_combat::encounter_run::party_hp(run.state());
        let hp = run.row(0).max_hp.unwrap() - 5;
        run.play(Command::Remove(0));
        assert_eq!(Vec::from_iter(party(&run).into_values()), [(hp, 0)]);
    }

    #[test]
    fn a_maximum_comes_from_the_sheet_while_sync_is_on() {
        let (mut run, _, max) = matched_with_sheet(5);
        let hp = run.row(0).hp();
        let refused = run.apply(Command::Health(0, hp, Some(max + 8)));
        assert_eq!(refused.unwrap_err(), MAX_FROM_SHEET);
        run.play(Command::Health(0, Some(max - 7), Some(max)));
        connected_tick(&mut run);
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 7);
        // A creature's HP choice in Setup reaches such a row: nothing changes.
        let mut setup = super::tests::run();
        linked(&mut setup, 0, "11");
        setup.fixture_row(0).npc = true;
        first_sync(&mut setup, 30, 0);
        setup.fixture_state().random = Random::controlled([1; 9]);
        let before = json(&setup);
        let refused = setup.apply(Command::HpBy(1, start::HpBy::Rolled));
        assert_eq!(
            (refused.unwrap_err().as_str(), json(&setup)),
            (MAX_FROM_SHEET, before)
        );
        // One set while sync was off is replaced, and the words say what went. The sheet
        // cannot hold more than its maximum, so nothing under 0 is sent.
        run.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Health(0, Some(max + 3), Some(max + 8)));
        first_sync(&mut run, max, 0);
        assert_eq!(run.row(0).max_hp, Some(max));
        assert!(conflicts(&run).is_empty());
        assert_eq!(run.syncs()[&0].values()["hp"]["removedHitPoints"], 0);
        let notice = run.notice.clone().unwrap();
        for words in [
            format!("maximum HP {} → {max}", max + 8),
            format!("HP {} → {max}", max + 3),
        ] {
            assert!(notice.contains(&words), "{notice}");
        }
        while run.step_count() > 0 {
            run.undo();
            assert_eq!(run.row(0).max_hp, Some(max));
        }
    }

    #[test]
    fn someone_back_with_no_initiative_is_last_until_the_dm_sets_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        run.play(Command::Initiative(1, Some(14)));
        run.play(Command::Initiative(2, Some(9)));
        run.play(Command::Presence(0, false));
        run.play(Command::Begin);
        assert_eq!(
            (run.state().order.as_slice(), run.current()),
            (&[1, 2, 0][..], Some(1))
        );
        run.play(Command::Next);
        run.play(Command::Presence(0, true));
        assert!(run.last_log().contains("no initiative"));
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        for turn in [0, 1] {
            run.play(Command::Next);
            assert_eq!(run.current(), Some(turn));
        }
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(
            (run.state().order.as_slice(), run.current()),
            (&[1, 0, 2][..], Some(1))
        );
        run.undo();
        assert_eq!(run.state().order, [1, 2, 0]);
        assert_eq!(run.row(0).initiative, None);
    }

    #[test]
    fn npc_rolls_follow_the_grouping_and_never_change_player_initiative() {
        use Grouping::*;
        let guard = creature();
        let mut roster = rows_of([guard.clone(), guard.clone(), guard, beast()]);
        roster[0].npc = false;
        roster[2].side = "rivals".into();
        roster[2].initiative_group = Some("wave".into());
        roster[3].initiative_group = Some("wave".into());
        // The Guards share a stat block. Only the first Guard shares the Beast's side, and
        // only the second Guard shares its explicit group.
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
            let before = json(&run);
            run.play(Command::RollNpcs(grouping));
            let totals: Vec<_> = run.rows().iter().map(|p| p.initiative).collect();
            assert_eq!(totals, expected.map(Some), "{grouping:?}");
            assert!(run.last_log().contains(grouping.label()));
            if grouping == BySide {
                // The first Guard leaves its shared roll with the Beast. Now
                // both Guards score 12 and the Beast's 12 is a separate tie.
                assert_eq!(run.row(1).shared_roll, run.row(3).shared_roll);
                run.play(Command::InitiativeBy(1, start::InitiativeBy::Score));
                assert_eq!(run.row(1).shared_roll, run.row(2).shared_roll);
                assert_ne!(run.row(1).shared_roll, run.row(3).shared_roll);
                assert!(run.ties().is_some());
                run.undo();
                assert_eq!(run.row(1).shared_roll, run.row(3).shared_roll);
            }
            run.undo();
            assert_eq!(json(&run), before, "the order, the totals and the dice");
        }
    }

    #[test]
    fn npc_initiative_and_hp_choices_and_tags_survive_saving() {
        use start::{HpBy, InitiativeBy};
        let mut run = run();
        run.fixture_row(0).npc = false;
        run.fixture_row(0).initiative = Some(19);
        run.fixture_state().random = Random::controlled([3, 3, 3, 15]);
        let rows = |run: &Run| {
            let rows = run.rows().iter();
            rows.map(|p| (p.initiative, p.initiative_by))
                .collect::<Vec<_>>()
        };
        let score = (Some(12), InitiativeBy::Score);
        run.play(Command::InitiativeBy(1, InitiativeBy::Score));
        assert_eq!(run.undo_label(), "Undo: initiative by score for 2 × Guard");
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(rows(&run)[1..], [score, score], "Roll NPCs keeps the score");
        assert_eq!(rows(&run)[0].0, Some(19), "and the player's total");
        run.play(Command::InitiativeBy(2, InitiativeBy::Roll));
        let rolled = (Some(5), InitiativeBy::Roll);
        assert_eq!(rows(&run)[1..], [rolled, rolled], "one roll for the group");
        run.fixture_state().random = Random::controlled([1, 2, 3, 8, 8, 8]);
        let before = json(&run);
        run.play(Command::HpBy(1, HpBy::Rolled));
        let hp = |run: &Run| {
            let rows = run.rows()[1..].iter();
            rows.map(|p| (p.hp(), p.max_hp, p.hp_by))
                .collect::<Vec<_>>()
        };
        let by = |hp: i64, by| (Some(hp), Some(hp), by);
        assert_eq!(hp(&run), [by(13, HpBy::Rolled), by(31, HpBy::Rolled)]);
        assert!(run.last_log().contains("HP rolled from 3d8 + 7"));
        assert_eq!(run.undo_label(), "Undo: rolled HP for 2 × Guard");
        let after = json(&run);
        run.undo();
        assert_eq!(json(&run), before);
        assert_eq!(
            run.redo_label().as_deref(),
            Some("Redo: rolled HP for 2 × Guard")
        );
        run.redo();
        assert_eq!(json(&run), after);
        run.play(Command::Tag(1, "  red   base ".into()));
        assert!(
            run.apply(Command::Tag(1, "x".repeat(start::TAG_LIMIT + 1)))
                .is_err()
        );
        run.play(Command::InitiativeBy(1, InitiativeBy::Score));
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let again = close_and_reopen(&mut run, campaign);
        assert_eq!((hp(&again), rows(&again)), (hp(&run), rows(&run)));
        assert_eq!(again.row(1).tag, "red base");
        // A value that Splat does not know stops only that file.
        let path = run.path().unwrap();
        let text = fs::read_to_string(path).unwrap();
        let typo = text.replace(
            "\"initiative_by\": \"score\"",
            "\"initiative_by\": \"scroe\"",
        );
        assert_ne!(typo, text);
        fs::write(path, &typo).unwrap();
        assert!(Run::open(path, campaign).err().unwrap().contains("scroe"));
        assert_eq!(fs::read_to_string(path).unwrap(), typo);
        run.play(Command::HpBy(2, HpBy::Average));
        assert_eq!(hp(&run), [by(20, HpBy::Average); 2]);
        // The stat block can change between the first arrival and the next.
        with_field(
            &mut run,
            2,
            "splat_creature",
            "hit_points_text",
            "12 (1d8 + 8)".into(),
        );
        run.fixture_state().random = Random::controlled([1, 2, 3, 4, 5]);
        run.play(Command::HpBy(1, HpBy::Rolled));
        assert_eq!(hp(&run), [by(13, HpBy::Rolled), by(12, HpBy::Rolled)]);
        run.play(Command::Remove(2));
        run.play(Command::HpBy(1, HpBy::Average));
        assert_eq!(run.undo_label(), "Undo: average HP for Guard 2 · red base");
        run.play(Command::InitiativeBy(1, InitiativeBy::Roll));
        assert_eq!(
            run.undo_label(),
            "Undo: initiative by roll for Guard 2 · red base"
        );
    }

    fn arrived(run: &Run) -> (String, String, impl Fn(&mut Run) + use<>) {
        let act = run.added.of(ON_RUN).expect("the arrival's result");
        let (offer, press) = act.offers[0].clone();
        (act.words.clone(), offer, move |run: &mut Run| press(run))
    }

    /// Whose turn each Next gives, as (round, participant).
    fn next_turns(run: &mut Run, count: usize) -> Vec<(u64, usize)> {
        let turn = |_| {
            let next = run.next_up();
            run.play(Command::Next);
            assert_eq!(
                run.current(),
                next,
                "the next turn is the one that Splat named"
            );
            (run.state().round, run.current().unwrap())
        };
        (0..count).map(turn).collect()
    }

    /// The turn never moves with a total, and each row acts once a round.
    #[test]
    fn a_live_initiative_total_moves_its_row_and_keeps_the_turn() {
        // The turns played, the row and its new total, the order at once, and the next turns.
        type Case<'a> = (usize, usize, i64, [usize; 3], &'a [(u64, usize)]);
        let ended = ["", " acts again this round.", " acts next round."];
        let words = [2, 1, 2, 0, 1, 0, 0, 1, 1];
        let cases: [Case; 9] = [
            // Another row: one that passed acts next round, one still to come acts in its place.
            (1, 2, 18, [0, 2, 1], &[(2, 0), (2, 2), (2, 1)]),
            (1, 0, 8, [1, 2, 0], &[(1, 2), (1, 0), (2, 1)]),
            (0, 2, 100, [2, 0, 1], &[(1, 1), (2, 2), (2, 0)]),
            // The current row moves when its turn ends: up, down as a delay, to the top.
            (2, 2, 18, [0, 1, 2], &[(2, 0), (2, 2), (2, 1)]),
            (0, 0, 12, [0, 1, 2], &[(1, 1), (1, 0), (1, 2)]),
            (2, 2, 25, [0, 1, 2], &[(2, 2), (2, 0), (2, 1)]),
            (0, 0, 17, [0, 1, 2], &[(1, 1), (1, 2), (2, 0)]),
            (1, 1, 1, [0, 1, 2], &[(1, 2), (1, 1), (2, 0)]),
            (0, 0, 1, [0, 1, 2], &[(1, 1), (1, 2), (1, 0)]),
        ];
        for ((turns, row, total, order, next), says) in cases.into_iter().zip(words) {
            let mut run = started();
            next_turns(&mut run, turns);
            let before = json(&run);
            let current = run.current();
            run.play(Command::Initiative(row, Some(total)));
            let line = format!("{}{}", run.row(row).shown_name(), ended[says]);
            let said = run.notice.as_ref().map(|said| said.ends_with(&line));
            assert_eq!(said, (says > 0).then_some(true), "{row} to {total}");
            assert_eq!(run.state().order, order, "{row} to {total}");
            assert_eq!(run.current(), current, "{row} to {total}");
            assert_eq!(next_turns(&mut run, 3), next, "{row} to {total}");
            for _ in 0..4 {
                run.undo();
            }
            assert_eq!(json(&run), before, "{row} to {total}");
        }
        let mut run = started();
        assert!(run.apply(Command::Initiative(1, None)).is_err());
        // A row placed while the current row waits goes beside the others.
        run.play(Command::Next);
        run.play(Command::Initiative(1, Some(1)));
        run.play(Command::Initiative(0, Some(5)));
        assert_eq!(run.state().order, [1, 2, 0]);
        assert_eq!(next_turns(&mut run, 3), [(1, 2), (1, 0), (1, 1)]);
        // A delay past an absent row.
        let mut run = started();
        run.play(Command::Presence(1, false));
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(next_turns(&mut run, 3), [(1, 0), (1, 2), (2, 0)]);
        // A delay past a dead one: the same creature acts again in this round. It is a new turn,
        // so nothing of the turn before it is left, also at Redo. Each count that the round passes
        // is said once, also at the place of the dead one.
        let mut run = started();
        run.play(Command::Damage(1, 99));
        for count in ["Lair action at 15", "Rally at 11"] {
            run.play(Command::Condition(2, count.into()));
        }
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(run.next_words().unwrap(), "Next: Guard 1");
        for redo in [false, true] {
            run.select(2);
            run.toggle_target(1);
            run.edit_amount("7".into());
            run.toggle_half(1);
            if redo {
                run.redo();
            } else {
                run.next_turn();
            }
            let now = (run.state().round, run.current(), run.page.selected);
            assert_eq!(
                (now, run.targets()),
                ((1, Some(0), 0), vec![0]),
                "redo {redo}"
            );
            assert!(
                run.amount().is_empty() && run.dock.shares.is_empty(),
                "redo {redo}"
            );
            assert_eq!(run.state().order, [1, 0, 2], "redo {redo}");
            assert_eq!(next_turns(&mut run, 2), [(1, 2), (2, 0)]);
            let said = [
                "Round 1: Guard 1’s turn. Lair action at 15.",
                "Round 1: Guard 3’s turn. Rally at 11.",
                "Round 2: Guard 1’s turn. Lair action at 15.",
            ];
            assert_eq!(run.state().log[run.log_len() - 3..], said, "redo {redo}");
            for _ in 0..3 {
                run.undo();
            }
            assert_eq!(
                (run.current(), &*run.state().order),
                (Some(0), &[0, 1, 2][..])
            );
        }
        let mut run = started();
        run.play(Command::Presence(1, false));
        run.play(Command::Initiative(0, Some(12)));
        next_turns(&mut run, 3);
        // With nobody present there is no turn until somebody is back.
        for index in 0..3 {
            run.play(Command::Presence(index, false));
        }
        assert_eq!((run.current(), run.next_up()), (None, None));
        assert_eq!(run.apply(Command::Next), Err(NOBODY_PRESENT.into()));
        let at = run.state().order[run.state().cursor];
        run.play(Command::Presence(at, true));
        assert_eq!(run.current(), Some(at));
    }

    /// Each count is said one time in a round, with the first turn below it, whatever the DM
    /// changes.
    #[test]
    fn a_round_says_each_count_once() {
        use Command::{Begin, Damage, Health, Initiative as Total, Next, Presence};
        const COUNTS: [i64; 10] = [30, 25, 22, 20, 17, 15, 12, 10, 7, 3];
        let a = |total| Total(0, Some(total));
        let b = |total| Total(1, Some(total));
        let c = |total| Total(2, Some(total));
        let late = |total| Command::Join(guard_group("Late", 1), Some(total), Joins::Group);
        let gone = |row| Presence(row, false);
        let dies = |row| Damage(row, 99);
        let dead = || Health(0, Some(0), Some(20));
        // A has 25, B 20, C 15 and D 10. The DM makes the changes in the setup (0), on the turn of
        // A (1) or on the turn of B (2). The totals are those of each turn of round 1, and of the
        // first one of round 2.
        type Case<'a> = (usize, Vec<Command>, &'a [i64]);
        let cases: [Case; 24] = [
            (1, vec![], &[25, 20, 15, 10, 25]),
            // The creature that has the turn goes down, up, or both.
            (1, vec![a(22)], &[25, 20, 15, 10, 22]),
            (1, vec![a(17)], &[25, 20, 17, 15, 10, 20]),
            (1, vec![a(12)], &[25, 20, 15, 12, 10, 20]),
            (1, vec![a(5)], &[25, 20, 15, 10, 5, 20]),
            (2, vec![b(23)], &[25, 20, 15, 10, 25]),
            (2, vec![b(28)], &[25, 20, 15, 10, 28]),
            (1, vec![a(5), a(21)], &[25, 20, 15, 10, 21]),
            // It goes down past a place that takes no turn.
            (1, vec![dies(1), a(17)], &[25, 17, 15, 10, 17]),
            (1, vec![gone(1), a(17)], &[25, 17, 15, 10, 17]),
            (1, vec![gone(1), dies(2), a(12)], &[25, 12, 10, 12]),
            // Another one moves.
            (2, vec![c(23)], &[25, 20, 10, 25]),
            (1, vec![b(5)], &[25, 15, 10, 5, 25]),
            // An arrival above or below the count, here or absent.
            (2, vec![late(22)], &[25, 20, 15, 10, 25]),
            (2, vec![late(17)], &[25, 20, 17, 15, 10, 25]),
            (2, vec![late(17), gone(4)], &[25, 20, 15, 10, 25]),
            (2, vec![b(5), late(22)], &[25, 20, 22, 15, 10, 5, 25]),
            (2, vec![b(5), late(22), gone(4)], &[25, 20, 15, 10, 5, 25]),
            // One leaves the fight.
            (2, vec![b(12), Command::Remove(1)], &[25, 20, 15, 10, 25]),
            (1, vec![Command::Remove(1)], &[25, 15, 10, 25]),
            // The one that has the turn stops.
            (2, vec![b(12), gone(1)], &[25, 20, 15, 10, 25]),
            (2, vec![dies(1)], &[25, 20, 15, 10, 25]),
            // The first one of the setup does not act.
            (0, vec![dead()], &[20, 15, 10, 20]),
            (0, vec![dead(), gone(1)], &[15, 10, 15]),
        ];
        for (at, (played, changes, totals)) in cases.into_iter().enumerate() {
            let case = format!("case {at}, turns {totals:?}");
            let four = rows_of(vec![creature(); 4]);
            let mut run = Run::new(Uuid::new_v4(), "Round".into(), four, String::new()).unwrap();
            for command in [a(25), b(20), c(15), Total(3, Some(10))] {
                run.play(command);
            }
            // D has the reminders, and no case changes it.
            for (letter, count) in ('a'..).zip(COUNTS) {
                run.play(Command::Condition(3, format!("Bell {letter} at {count}")));
            }
            let mut turns = Vec::new();
            let mut act = |run: &mut Run, command| {
                let (before, lines) = (json(run), run.log_len());
                run.play(command);
                let after = json(run);
                run.undo();
                assert_eq!(json(run), before, "{case}: Undo");
                run.redo();
                assert_eq!(json(run), after, "{case}: Redo");
                let bells = |text: &str| {
                    let bells = text.split("Bell ").skip(1);
                    let bells = bells.map(|bell| bell[5..].split('.').next().unwrap().parse());
                    bells.collect::<Result<Vec<i64>, _>>().unwrap()
                };
                let shown = bells(&run.state().said.join(". "));
                let new = run.state().log[lines..].join(" ");
                let bells = bells(&new);
                if new.contains("’s turn.") || !bells.is_empty() {
                    let total = run.row(run.current().unwrap()).initiative;
                    turns.push((total.unwrap(), bells));
                }
                // The reminders of the turn stay on screen until the next one.
                let said = turns.last().map_or(&[][..], |(_, bells)| bells);
                assert_eq!(shown, said, "{case}");
            };
            for command in [Begin, Next].into_iter().take(played).chain(changes) {
                act(&mut run, command);
            }
            if played == 0 {
                act(&mut run, Begin);
            }
            while run.state().round == 1 {
                act(&mut run, Next);
            }
            // Round 2 starts with what is left of round 1, and with the counts above its first turn.
            let last = totals.len() - 1;
            let below = |count| totals[..last].iter().position(|total| *total < count);
            let bells = |place: usize| {
                let left = move |count: &i64| below(*count).unwrap_or(last) == place;
                let above = move |count: &i64| place == last && *count > totals[last];
                let left = COUNTS.into_iter().filter(left);
                Vec::from_iter(left.chain(COUNTS.into_iter().filter(above)))
            };
            let places = totals.iter().enumerate();
            let expected = Vec::from_iter(places.map(|(place, total)| (*total, bells(place))));
            assert_eq!(turns, expected, "{case}");
        }
    }

    #[test]
    fn a_tie_keeps_its_order_unless_the_campaign_uses_the_roster() {
        for (roster_ties, first, order) in [(true, 0, [0, 1, 2]), (false, 1, [0, 2, 1])] {
            let mut run = run();
            run.initiative.roster_ties = roster_ties;
            run.play(Command::Initiative(1, Some(20)));
            run.play(Command::Initiative(0, Some(20)));
            run.play(Command::Initiative(2, Some(10)));
            let preview = run.state().order.clone();
            run.play(Command::Begin);
            assert_eq!((run.current(), &run.state().order), (Some(first), &preview));

            // The DM put the later roster row first in a tie of their own.
            let mut run = super::tests::run();
            run.initiative.roster_ties = roster_ties;
            begin(&mut run);
            run.fixture_row(1).initiative = Some(12);
            run.fixture_row(2).initiative = Some(12);
            run.fixture_state().order = vec![0, 2, 1];
            // A tie out of roster order is no change to wait for: each acts once a round.
            assert_eq!(next_turns(&mut run, 4), [(1, 2), (1, 1), (2, 0), (2, 2)]);
            (0..4).for_each(|_| run.undo());
            run.play(Command::Initiative(2, Some(12)));
            assert_eq!(
                (run.state().order.as_slice(), run.current()),
                (&order[..], Some(0))
            );
        }
    }

    #[test]
    fn a_turn_from_another_page_lets_go_of_the_targets() {
        let mut run = started();
        run.toggle_target(1);
        run.edit_amount("5".into());
        run.next_turn();
        assert_eq!((run.targets(), run.amount()), (vec![1], ""));
        // Ctrl+click on the selected row gives the selection to another target.
        run.toggle_target(2);
        run.toggle_target(1);
        assert_eq!((run.page.selected, run.targets()), (2, vec![2]));
    }

    #[test]
    fn a_setup_total_is_one_step_and_undo_gives_back_the_files_bytes() {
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
        run.save().unwrap();
        run.play(Command::Initiative(0, Some(15)));
        assert_eq!((run.step_count(), run.row(0).initiative), (1, Some(15)));
        run.save().unwrap();
        run.undo();
        assert_eq!(fs::read(&path).unwrap(), before);
        run.redo();
        assert_eq!(run.row(0).initiative, Some(15));
        run.play(Command::Initiative(1, Some(3)));
        assert_eq!(run.step_count(), 2, "another row is another step");
        run.play(Command::RollInitiative(1));
        let rolled = run.row(1).initiative;
        run.play(Command::Initiative(1, Some(4)));
        run.undo();
        assert_eq!(
            run.row(1).initiative,
            rolled,
            "digits are no part of a roll"
        );
    }

    #[test]
    fn a_refused_roll_keeps_the_typed_totals_and_the_mode_counts() {
        let mut run = run();
        run.fixture_state().random = Random::controlled([18, 4, 10, 12]);
        run.fixture_row(0).initiative_mode = -1;
        run.fixture_row(2).initiative_bonus = None;
        let key = run.row(2).key.clone();
        run.type_in(&key, Field::Total, "-");
        let before = json(&run);
        run.roll_npcs(Grouping::Individual);
        assert!(run.error.is_some() && json(&run) == before);
        assert_eq!(run.typed(&key, Field::Total), Some("-"));
        let refusal = run.error.clone().unwrap();
        assert!(
            refusal.contains("Guard 3") && refusal.contains("Edit"),
            "{refusal}"
        );
        assert!(!refusal.contains("type a total"), "{refusal}");
        run.edit_total(2, "15");
        run.roll_npcs(Grouping::Individual);
        assert_eq!(run.error.as_ref(), Some(&refusal));
        assert_eq!(run.row(2).initiative, Some(15));
        run.play(Command::Bonus(2, Some(2)));
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.row(0).initiative, Some(6), "disadvantage");
        assert_eq!(run.row(2).initiative, Some(14));
    }

    fn gems(key: &str, typed: Option<i64>, text: &str) -> crate::roll_table::TableRoll {
        let row = crate::roll_table::RollRow {
            min: 1,
            max: 2,
            text: text.into(),
        };
        crate::roll_table::TableRoll {
            key: key.into(),
            dice: "1d2".into(),
            typed,
            rows: vec![row],
        }
    }

    #[test]
    fn the_encounters_new_words_reach_its_run_and_leave_the_fight() {
        let mut run = run();
        run.setup_details = "Only words.".into();
        assert_eq!(run.prep(), ("Only words.", None));
        run.setup_details = format!("Ash falls.\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```");
        let encounter = Uuid::new_v4();
        run.source = encounter;
        begin(&mut run);
        run.play(Command::Damage(0, 3));
        run.unsaved = false;
        let state = json(&run);
        assert!(!run.follow_prep(Uuid::new_v4(), "Other words."));
        assert!(!run.unsaved && run.prep().0 == "Ash falls.");
        assert!(run.follow_prep(encounter, "The bridge groans.\n"));
        let (prep, technical) = run.prep();
        assert_eq!(prep, "The bridge groans.");
        assert!(technical.unwrap().contains("roster: []"));
        assert!(run.unsaved && json(&run) == state);
        assert!(!run.follow_prep(encounter, "The bridge groans."));
    }

    /// The Undo list is no proof that nothing was done: a sheet update can empty it.
    #[test]
    fn a_setup_with_nothing_done_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        let campaign = stored(&mut run, dir.path());
        linked(&mut run, 0, "11");
        let id = run.row(0).definition.id;
        run.starting_hp(vec![(0, CarryHp::Both)], &carry(0, id));
        assert_eq!(health(&run, 0), (Some(7), 2));
        first_sync(&mut run, 20, 5);
        let read = (conflicts(&run), health(&run, 0));
        assert_eq!(
            read,
            (vec![], (Some(15), 0)),
            "no DM changed the carried HP"
        );
        assert!(run.untouched_setup(false), "the sheet has its own values");
        run.ad_hoc.hp = "12x".into();
        assert!(
            !run.untouched_setup(false),
            "an unfinished arrival needs this file"
        );
        run.ad_hoc.hp.clear();
        assert!(run.untouched_setup(false));
        run.roll_table(gems("gifts", Some(2), "A potion")).unwrap();
        assert!(!run.untouched_setup(false), "the Log has the result");
        run.undo();
        assert!(run.untouched_setup(false));
        run.play(Command::Tag(0, "Red".into()));
        read_sheet(&mut run, 20, 9);
        assert!(run.steps.is_empty() && !run.untouched_setup(false));
        assert_eq!(run.remove_untouched_setup(false), None);
        assert!(run.path().unwrap().exists());
        // One that came back from its file was kept for a reason.
        run.play(Command::Tag(0, String::new()));
        assert!(!close_and_reopen(&mut run, campaign).untouched_setup(false));
        assert!(run.untouched_setup(false));
        // Healing that a read-only sheet cannot take is only in this file.
        let mut read_only = sheet(5, &[]);
        read_only["canEdit"] = false.into();
        read_full_sheet(&mut run, &read_only);
        assert!(run.untouched_setup(false));
        run.play(Command::Heal(0, 2));
        connected_tick(&mut run);
        assert!(run.request_close() && !run.untouched_setup(false));
        run.undo();
        run.spent_inspiration.insert(run.row(0).key.clone());
        assert!(!run.untouched_setup(false), "it waits for the sheet too");
        run.spent_inspiration.clear();
        // A file with a change from outside stays. Other line endings are no change.
        let path = run.path().unwrap().to_owned();
        let words = fs::read_to_string(&path).unwrap();
        for (outside, stays) in [
            (format!("{words}\n# Mine\n"), true),
            (words.replace('\n', "\r\n"), false),
        ] {
            fs::write(&path, outside).unwrap();
            assert_eq!(run.remove_untouched_setup(false), None);
            assert_eq!(path.exists(), stays);
        }
    }

    /// Each state of a roll on a table: the file goes only when no result stands.
    #[test]
    fn a_roll_keeps_the_file_of_a_setup_while_its_result_stands() {
        // Steps that come back to where they were, as many as the Undo list holds.
        let fill = |run: &mut Run| {
            for at in 0..UNDO_LIMIT {
                let words = ["Red", ""][at % 2].into();
                run.play(Command::Tag(0, words));
            }
        };
        let undo = |run: &mut Run| run.undo();
        let redo = |run: &mut Run| {
            run.undo();
            run.redo();
        };
        let none = |_: &mut Run| {};
        type Act<'a> = &'a dyn Fn(&mut Run);
        let ways: [(&str, [Act<'_>; 2], bool); 6] = [
            ("rolled", [&none, &none], true),
            ("taken back", [&undo, &none], false),
            ("put back", [&redo, &none], true),
            ("out of the Undo list", [&none, &fill], true),
            ("taken back, then other steps", [&undo, &fill], false),
            ("put back, then out of the list", [&redo, &fill], true),
        ];
        for (way, acts, stands) in ways {
            let dir = tempfile::tempdir().unwrap();
            let mut run = run();
            stored(&mut run, dir.path());
            run.starting_hp(Vec::new(), &Carry::default());
            run.roll_table(gems("gifts", Some(2), "A potion")).unwrap();
            for act in acts {
                act(&mut run);
            }
            run.save().unwrap();
            let path = run.path().unwrap().to_owned();
            assert_eq!(run.remove_untouched_setup(false), None);
            assert_eq!(path.exists(), stands, "{way}");
            let saved = fs::read_to_string(&path).unwrap_or_default();
            assert_eq!(saved.contains("A potion"), stands, "{way}");
        }
    }

    #[test]
    fn a_rest_fills_a_saved_setup_once_and_the_saved_hp_is_one_press_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut setup = run();
        linked(&mut setup, 0, "42");
        linked(&mut setup, 1, "43");
        let rested = |id| told(&[Told::rest(id, id as u64)], true).carry(std::iter::empty());
        setup.starting_hp(vec![(0, CarryHp::Both), (1, CarryHp::Both)], &rested(1));
        let saved = [(Some(3), 2), (Some(5), 0), (Some(1), 0)];
        for (row, (hp, temporary)) in saved.into_iter().enumerate() {
            setup.fixture_row(row).set_hp(hp);
            setup.fixture_row(row).temporary_hp = temporary;
        }
        setup.fixture_row(0).failures = 2;
        let hp = |run: &Run| [0, 1, 2].map(|row| health(run, row));
        let offered = |run: &Run| {
            let notes = run.notes();
            let mut choices = notes.iter().flat_map(|note| &note.choices);
            choices.any(|(words, _)| words == "Use the saved HP")
        };
        let note = |run: &Run| run.notes().first().map(|note| note.words.clone());
        let campaign = stored(&mut setup, dir.path());
        let mut run = close_and_reopen(&mut setup, campaign);
        run.follow_party(&rested(1));
        assert_eq!((hp(&run), offered(&run)), (saved, false), "no new rest");
        let mut run = close_and_reopen(&mut run, campaign);
        run.follow_party(&rested(2));
        // The third row is no hero.
        let full = [(Some(20), 0), (Some(20), 0), saved[2]];
        let line = "Party HP from the long rest: Guard 1 at 20/20 and Guard 2 at 20/20.";
        assert_eq!((hp(&run), run.last_log().as_str()), (full, line));
        assert!(offered(&run));
        let kept = "Guard 1 at 3/20 with 2 temporary HP and Guard 2 at 5/20.";
        assert_eq!(
            note(&run),
            Some(format!(
                "{SINCE_SAVED} Party HP from the long rest. Saved: {kept}"
            ))
        );
        run.fix(Fix::UseSheets);
        assert_eq!((hp(&run), offered(&run)), (saved, false));
        assert!(run.last_log().ends_with(kept));
        assert_eq!(run.undo_label(), "Undo: use saved HP");
        run.undo();
        assert_eq!((hp(&run), offered(&run)), (full, true));
        run.play(Command::Health(0, Some(1), Some(20)));
        run.fix(Fix::UseSheets);
        assert_eq!(
            hp(&run),
            [(Some(1), 0), saved[1], saved[2]],
            "a later change stays"
        );
        // The place in the story is saved: the same rest never comes twice, also with a later
        // order, and none in a fight.
        let mut run = close_and_reopen(&mut run, campaign);
        run.follow_party(&told(&[Told::rest(2, 9)], true).carry(std::iter::empty()));
        assert_eq!(health(&run, 0), (Some(1), 0));
        begin(&mut run);
        run.follow_party(&rested(10));
        assert_eq!(health(&run, 0), (Some(1), 0));
        let dir = tempfile::tempdir().unwrap();
        let mut setup = super::tests::run();
        linked(&mut setup, 0, "42");
        setup.starting_hp(vec![(0, CarryHp::Both)], &Carry::default());
        let campaign = stored(&mut setup, dir.path());
        let mut setup = close_and_reopen(&mut setup, campaign);
        // After a rest of an older session the page has no full HP for all.
        let member = setup.row(0).definition.id;
        let sheet = Sheet {
            max: Some(20),
            hp: Some(12),
            temp: 1,
        };
        let party = std::iter::once((member, sheet, [None; 2]));
        setup.follow_party(&told(&[Told::rest(1, 4)], false).carry(party));
        assert_eq!(health(&setup, 0), (Some(12), 1));
        let saved = "Saved: Guard 1 at 17/20 with 3 temporary HP.";
        assert_eq!(
            note(&setup),
            Some(format!("{SINCE_SAVED} Party HP from the sheet. {saved}"))
        );
    }

    fn hero(id: Uuid) -> Entry {
        Entry::parse("Hero.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {id}\nsplat_kind: creature\nsplat_name: Hero\nsplat_creature: {{size: medium}}\nsplat_external: {{provider: test}}\nsplat_stats:\n  max_hp: {{value: 41}}\n  initiative: {{value: 3}}\nsplat_initial:\n  hp: 11\n"), "").expect("schema-2 fixture")).unwrap()
    }

    fn next_fight(id: Uuid) -> Run {
        let rows = rows_of([hero(id), creature()]);
        Run::new(Uuid::new_v4(), "Next".into(), rows, String::new()).unwrap()
    }

    fn carry(rest_order: u64, id: Uuid) -> Carry {
        let shrine = Told {
            fight: Some(("the shrine", None)),
            ..Told::rest(3, 3)
        };
        let story = match rest_order {
            0 => vec![Told::fight(1, 1, "the bridge", &[(id, (7, 2))])],
            _ => vec![Told::rest(2, rest_order), shrine],
        };
        let party = std::iter::once((id, Sheet::default(), [None; 2]));
        told(&story, true).carry(party.filter(|_| rest_order == 0))
    }

    #[test]
    fn setup_and_log_name_the_source_of_each_corrected_value() {
        let id = Uuid::new_v4();
        let fight = Told::fight(1, 1, "Bridge", &[(id, (9, 3))]);
        let story = told(&[fight], true);
        let page = |n| Some(story.own(id, Some(n)));
        let rest = told(&[Told::rest(2, 2)], true);
        for (story, own, expected, from) in [
            (
                &story,
                [page(7), None],
                (Some(7), 3),
                "Party HP from the Party page, temporary HP from Bridge",
            ),
            (
                &story,
                [None, page(4)],
                (Some(9), 4),
                "Party HP from Bridge, temporary HP from the Party page",
            ),
            (
                &story,
                [page(7), page(4)],
                (Some(7), 4),
                "Party HP from the Party page",
            ),
            (
                &rest,
                [Some(rest.own(id, Some(7))), None],
                (Some(7), 0),
                "Party HP from the Party page",
            ),
        ] {
            let carry = story.carry(std::iter::once((id, Sheet::default(), own)));
            let mut run = next_fight(id);
            run.starting_hp(vec![(0, CarryHp::Both)], &carry);
            assert_eq!(health(&run, 0), expected);
            assert!(
                run.last_log().starts_with(&format!("{from}: ")),
                "{}",
                run.last_log()
            );
            assert!(run.notes()[0].words.starts_with(&format!("{from}. ")));
            run.fix(Fix::UseSheets);
            assert_eq!(health(&run, 0), (Some(11), 0));
            run.undo();
            assert_eq!(health(&run, 0), expected);
            assert!(run.notes()[0].words.starts_with(from));
        }
    }

    #[test]
    fn a_player_starts_from_the_last_fight_and_the_sheet_is_one_press_back() {
        let id = Uuid::new_v4();
        let (last_fight, rest) = (carry(0, id), carry(1, id));
        let mut run = next_fight(id);
        let guard = health(&run, 1);
        run.starting_hp(vec![(1, CarryHp::Both)], &last_fight);
        let nothing = run.last_log().clone();
        assert_eq!(nothing, "Fight prepared from the saved encounter.");
        run.starting_hp(vec![(0, CarryHp::Both), (1, CarryHp::Both)], &last_fight);
        assert_eq!((health(&run, 0), health(&run, 1)), ((Some(7), 2), guard));
        let line = "Party HP from the bridge: Hero at 7/41 with 2 temporary HP.";
        let party = [0; 4].map(|row| (row, run.row(row).clone()));
        assert_eq!(
            hp_line(&party).matches("Hero at ").count(),
            4,
            "each player"
        );
        assert_eq!(run.last_log(), line);
        assert_eq!(run.state().last_change.as_ref(), Some(run.last_log()));
        run.follow_party(&rest);
        assert_eq!(health(&run, 0), (Some(41), 0));
        assert!(run.notes()[0].words.contains("the shrine"));
        run.follow_party(&last_fight);
        assert_eq!(health(&run, 0), (Some(7), 2));
        run.fix(Fix::UseSheets);
        assert_eq!(health(&run, 0), (Some(11), 0));
        let started = &run.row(0).started;
        assert_eq!((started.hp, started.temp), health(&run, 0), "no change");
        assert_eq!(run.undo_label(), "Undo: use starting HP");
        run.undo();
        assert_eq!(health(&run, 0), (Some(7), 2));
        // The backup has 11 HP. Lowering the maximum must also limit the offer.
        run.play(Command::Health(0, Some(7), Some(9)));
        run.follow_party(&last_fight);
        assert!(run.notes()[0].words.contains("Hero at 9/9"));
        run.fix(Fix::UseSheets);
        assert_eq!(health(&run, 0), (Some(9), 0));
        assert!(run.row(0).health_known());
        run.undo();
        assert_eq!(health(&run, 0), (Some(7), 2));
        assert_eq!(run.row(0).max_hp, Some(9));
        run.undo();
        run.follow_party(&last_fight);
        // Nor do the sheets and another session change a hero who left.
        run.play(Command::Remove(0));
        let steps = run.step_count();
        run.fix(Fix::UseSheets);
        run.follow_party(&rest);
        assert_eq!((health(&run, 0), run.step_count()), ((Some(7), 2), steps));
        run.undo();
        run.follow_party(&last_fight);
        // Another session changes no value that the DM gave. A newer rest does.
        run.play(Command::Damage(0, 1));
        let given = health(&run, 0);
        let bridge = Told::fight(1, 1, "the bridge", &[(id, (7, 2))]);
        let party = std::iter::once((id, Sheet::default(), [None; 2]));
        run.follow_party(&told(&[bridge], false).carry(party));
        assert_eq!(health(&run, 0), given);
        run.follow_party(&rest);
        assert_eq!(health(&run, 0), (Some(41), 0));

        // The encounter changes the maximum. The HP is the sheet's: there is nothing to go back to.
        let party = |sheet: Sheet| std::iter::once((id, sheet, [None; 2]));
        let start = |row: Participant, carry: &Carry| {
            let run = Run::new(Uuid::new_v4(), "Next".into(), vec![row], String::new());
            let mut run = run.unwrap();
            run.starting_hp(vec![(0, CarryHp::Both)], carry);
            run
        };
        let (key, more, none) = ("hero".into(), changed("max_hp: {set: 60}"), Mapping::new());
        // D&D Beyond sets the maximum of a linked hero, so this one is not linked.
        let mut own = hero(id);
        own.fields.remove("splat_external");
        for field in ["splat_party", "splat_character"] {
            own.fields.insert(field.into(), Value::Bool(true));
        }
        let row = Participant::with_overrides(key, "party".into(), own, &none, &more, true);
        let hurt = Sheet {
            hp: Some(11),
            ..Sheet::default()
        };
        let run = start(row.unwrap(), &told(&[], true).carry(party(hurt)));
        assert_eq!((health(&run, 0), run.notes().len()), ((Some(11), 0), 0));
        // With no known maximum a rest gives no HP, and it still ends temporary HP.
        let mut row = rows_of([hero(id)]).remove(0);
        row.temporary_hp = 4;
        let sheet = Sheet {
            temp: 4,
            ..Sheet::default()
        };
        let run = start(row, &told(&[Told::rest(2, 1)], true).carry(party(sheet)));
        assert_eq!(health(&run, 0), (Some(11), 0));
    }

    /// Neither an Undo nor a sync that stopped leaves a number of the DM in a setup.
    #[test]
    fn a_setup_follows_party_after_an_undo_and_after_a_sync() {
        let id = Uuid::new_v4();
        let (last_fight, rest) = (carry(0, id), carry(1, id));
        let mut run = next_fight(id);
        run.starting_hp(vec![(0, CarryHp::Both)], &last_fight);
        let sheet = Sheet {
            max: Some(41),
            hp: Some(30),
            temp: 0,
        };
        let party = std::iter::once((id, sheet, [None; 2]));
        let bridge = Told::fight(1, 1, "the bridge", &[(id, (7, 2))]);
        let other = told(&[bridge], false).carry(party);
        // Party can have another number at the Undo than at the damage.
        for (session, gives) in [(&last_fight, (Some(7), 2)), (&other, (Some(30), 0))] {
            run.play(Command::Damage(0, 4));
            run.follow_party(&last_fight);
            run.play(Command::Damage(0, 1));
            run.follow_party(&last_fight);
            run.follow_party(session);
            assert_eq!(health(&run, 0), (Some(4), 0), "the DM's number stays");
            run.undo();
            run.follow_party(session);
            run.undo();
            run.follow_party(session);
            assert_eq!(health(&run, 0), gives, "after the Undo");
        }
        linked(&mut run, 0, "11");
        first_sync(&mut run, 41, 20);
        run.follow_party(&rest);
        assert_eq!(health(&run, 0), (Some(21), 0), "a live sheet gives the HP");
        run.syncs.get_mut(&0).unwrap().stop();
        run.follow_party(&rest);
        assert_eq!(health(&run, 0), (Some(41), 0), "the sync stopped");
    }

    /// Party gave the same number before, with another maximum or before a rest. The DM sets it now.
    #[test]
    fn a_number_that_the_dm_sets_stays_when_party_gave_the_same_one_before() {
        let id = Uuid::new_v4();
        let mut run = next_fight(id);
        let sheet = Sheet {
            max: Some(41),
            hp: Some(41),
            temp: 0,
        };
        let party = std::iter::once((id, sheet, [None; 2]));
        let full = told(&[], true).carry(party);
        run.starting_hp(vec![(0, CarryHp::Both)], &full);
        run.play(Command::Health(0, Some(41), Some(50)));
        run.follow_party(&full);
        run.play(Command::Damage(0, 5));
        run.follow_party(&full);
        run.undo();
        run.follow_party(&full);
        assert_eq!(health(&run, 0), (Some(41), 0), "a new maximum");

        let party = std::iter::once((id, Sheet::default(), [None; 2]));
        let bridge = Told::fight(1, 1, "the bridge", &[(id, (7, 5))]);
        let mut run = next_fight(id);
        run.starting_hp(
            vec![(0, CarryHp::Both)],
            &told(&[bridge], true).carry(party),
        );
        assert_eq!(health(&run, 0), (Some(7), 5));
        let rest = carry(1, id);
        run.play(Command::TempHp(0, 0));
        run.follow_party(&rest);
        run.play(Command::TempHp(0, 5));
        run.follow_party(&rest);
        assert_eq!(health(&run, 0), (Some(41), 5), "after a rest");
    }

    /// Without HP the hero cannot fight. The row comes back absent, so that Edit can set it.
    #[test]
    fn a_hero_who_left_without_hp_comes_back_as_a_row_to_correct() {
        let id = Uuid::new_v4();
        let rows = rows_of([hero(id), creature(), creature()]);
        let mut run = Run::new(Uuid::new_v4(), "Next".into(), rows, String::new()).unwrap();
        run.party = Some(Arc::new(vec![known(hero(id))]));
        run.play(Command::Health(0, None, None));
        run.play(Command::Remove(0));
        begin(&mut run);
        run.member_joins(id, &Carry::default());
        let refused = run.error.clone().unwrap();
        assert!(
            refused.contains("Set current and maximum HP in Edit first."),
            "{refused}"
        );
        assert!(run.state().has(0) && !run.row(0).present);
        run.play(Command::Health(0, Some(9), Some(41)));
        run.member_joins(id, &Carry::default());
        assert!(run.error.is_none() && run.row(0).present);
    }

    /// The writer reads the file again at the press, and a refusal keeps the typed total.
    #[test]
    fn a_late_party_member_joins_with_the_carried_hp_and_their_own_total() {
        let id = Uuid::new_v4();
        let last_fight = carry(0, id);
        let mut late = started();
        late.fixture_row(1).side = "party".into();
        late.play(Command::Damage(0, 2));
        late.party = Some(Arc::new(vec![known(hero(id))]));
        let offered = |run: &Run| {
            let joins = run.members_to_join();
            joins.iter().map(|join| join.absent).collect::<Vec<_>>()
        };
        assert_eq!(offered(&late), [None]);
        let key = id.to_string();
        late.type_in(&key, Field::Total, "10");
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut late, dir.path());
        let path = late.path().unwrap().to_owned();
        let before = fs::read(&path).unwrap();
        fs::write(&path, b"outside").unwrap();
        late.member_joins(id, &last_fight);
        assert!(late.has_disk_conflict() && late.participant_count() == 3);
        assert_eq!(late.typed(&key, Field::Total), Some("10"));
        assert_eq!(fs::read(&path).unwrap(), b"outside");
        fs::write(&path, before).unwrap();
        late.member_joins(id, &last_fight);
        let saved = Run::open(&path, campaign).unwrap();
        for run in [&late, &saved] {
            let p = run.row(3);
            assert_eq!(
                (hp_of(p), p.initiative, p.npc),
                ((Some(7), 2), Some(10), false)
            );
        }
        assert_eq!(late.typed(&key, Field::Total), None);
        assert_eq!(late.undo_label(), "Undo: add Hero");
        // A tie: the footer offers Move, as for any arrival, and the turn stays.
        // The result keeps its own words when the Log goes on.
        late.state.log.push("Guard’s sheet changed.".into());
        let (said, words, press) = arrived(&late);
        assert!(said.starts_with("Hero joins at 10. "), "{said}");
        assert!(words.starts_with("Move Hero before Guard 3"), "{words}");
        press(&mut late);
        assert_eq!(
            (late.state().order.as_slice(), late.current()),
            (&[0, 1, 3, 2][..], Some(0))
        );
        late.undo();
        assert_eq!(late.state().order, [0, 1, 2, 3]);
        // A member who is here is not offered. One marked absent comes back by the same press.
        assert!(offered(&late).is_empty());
        late.play(Command::Presence(3, false));
        assert_eq!(offered(&late), [Some(3)]);
        late.member_joins(id, &Carry::default());
        assert!(late.row(3).present && late.participant_count() == 4);
        // So does one whom the DM took out, with the same row and HP.
        linked(&mut late, 3, "11");
        late.play(Command::Remove(3));
        assert!(late.linked_participants().is_empty() && late.party_now().is_empty());
        assert_eq!(offered(&late), [Some(3)]);
        late.member_joins(id, &Carry::default());
        assert_eq!(late.state().order, [0, 1, 2, 3]);
        assert_eq!(
            (hp_of(late.row(3)), late.linked_participants()),
            ((Some(7), 2), vec![3])
        );
        for _ in 0..5 {
            late.undo();
        }
        assert_eq!((late.participant_count(), offered(&late)), (3, vec![None]));
        assert_eq!(late.typed(&key, Field::Total), Some("10"));
        // Redo plays the original step. It leaves a replacement for the next Undo.
        late.type_in(&key, Field::Total, "+12");
        late.redo();
        assert_eq!(late.row(3).initiative, Some(10));
        // Mark present has no field when the player already has a total.
        late.play(Command::Presence(3, false));
        late.member_joins(id, &last_fight);
        assert!(late.row(3).present);
        assert_eq!(late.row(3).initiative, Some(10));
        late.undo();
        late.undo();
        late.undo();
        assert_eq!(late.typed(&key, Field::Total), Some("+12"));
        late.member_joins(id, &last_fight);
        assert_eq!(late.row(3).initiative, Some(12));
        late.undo();
        assert_eq!(late.take_typed(&key, Field::Total).as_deref(), Some("+12"));
        late.redo();
        late.undo();
        assert_eq!(late.typed(&key, Field::Total), None, "cleared after Undo");
        // By side, a player still rolls their own.
        late.initiative.grouping = Grouping::BySide;
        late.member_joins(id, &Carry::default());
        let roll = |row: usize| late.row(row).shared_roll.clone();
        assert_ne!(roll(3), roll(1));
        let line = late.last_log();
        assert!(
            line.starts_with("Hero joins at ") && line.contains(" + 3)."),
            "{line}"
        );
    }

    /// The DM goes back to fight A in a later session, after fight B.
    #[test]
    fn undo_takes_a_fight_out_of_the_session_that_the_undone_turn_put_it_in() {
        use crate::timeline::{Book, FILE, RunFact, last_play};
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Runs");
        fs::create_dir(&dir).unwrap();
        let (campaign, sessions) = (Uuid::new_v4(), [Uuid::new_v4(), Uuid::new_v4()]);
        let open = || {
            let mut book = Book::default();
            book.open(Some(temp.path()));
            book
        };
        let mut book = open();
        let tell = |book: &mut Book, said: &mut Option<RunFact>, run: &mut Run, at: usize| {
            let fact = run.timeline_fact();
            book.record_change(said.as_ref(), &fact, Some(sessions[at]), None);
            *said = Some(fact);
            book.save();
            run.save().unwrap();
        };
        let [a, b] = ["A", "B"].map(|name| {
            let mut run = run();
            run.name = name.into();
            let place = run.configure_storage(campaign, &dir, Initiative::default());
            place.unwrap();
            let mut said = Some(run.timeline_fact());
            begin(&mut run);
            tell(&mut book, &mut said, &mut run, 0);
            (run.id, run.path().unwrap().to_owned())
        });
        let words = || fs::read_to_string(temp.path().join(FILE)).unwrap();
        let later = |book: &Book| book.run_is_in(a.0, Some(sessions[1]));

        let (mut run, mut said) = (Run::open(&a.1, campaign).unwrap(), None);
        tell(&mut book, &mut said, &mut run, 1);
        let before = words();
        assert_eq!(last_play(book.events()), Some(b.0));
        run.play(Command::Next);
        for _ in 0..2 {
            tell(&mut book, &mut said, &mut run, 1);
            assert!(later(&book));
            assert_eq!(last_play(book.events()), Some(a.0));
            run.undo();
            tell(&mut book, &mut said, &mut run, 1);
            assert_eq!(words(), before);
            run.redo();
        }
        tell(&mut book, &mut said, &mut run, 1);
        run.play(Command::Damage(1, 3));
        tell(&mut book, &mut said, &mut run, 1);
        run.undo();
        tell(&mut book, &mut said, &mut run, 1);
        assert!(later(&book), "the turn stands");

        // A fight that is opened again has no steps, in the same book and after a restart.
        let played = words();
        for mut book in [book, open()] {
            let (mut run, mut said) = (Run::open(&a.1, campaign).unwrap(), None);
            tell(&mut book, &mut said, &mut run, 1);
            assert_eq!(words(), played);
            run.play(Command::Next);
            tell(&mut book, &mut said, &mut run, 1);
            run.undo();
            tell(&mut book, &mut said, &mut run, 1);
            assert_eq!(words(), played);
        }
    }

    /// Fight A, then fight B, which ends by mistake. After a restart only B goes on, by what
    /// the Timeline's file says at the press, and Undo goes back through all of it.
    #[test]
    fn the_fight_played_last_goes_on_and_an_older_one_says_why_not() {
        use crate::timeline::{Book, FILE, last_play};
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Runs");
        fs::create_dir(&dir).unwrap();
        let (campaign, played) = (Uuid::new_v4(), Uuid::new_v4());
        let open = || {
            let mut book = Book::default();
            book.open(Some(temp.path()));
            book
        };
        // What the app does after each step: it tells the Timeline what changed, and saves both.
        let tell = |book: &mut Book, said: &mut crate::timeline::RunFact, run: &mut Run| {
            let fact = run.timeline_fact();
            book.record_change(Some(said), &fact, Some(played), None);
            *said = fact;
            book.save();
            run.save().unwrap();
        };
        let mut book = open();
        let mut fight = |name: &str| {
            let mut run = run();
            run.name = name.into();
            let place = run.configure_storage(campaign, &dir, Initiative::default());
            place.unwrap();
            let mut said = run.timeline_fact();
            let previous = last_play(book.events());
            begin(&mut run);
            tell(&mut book, &mut said, &mut run);
            if let Some(earlier) = previous {
                let path = temp.path().join(FILE);
                let words = fs::read_to_string(&path).unwrap();
                let noted = words.replace("Result: Round 1", "Result: The orcs fled.");
                assert_ne!(words, noted);
                fs::write(&path, &noted).unwrap();
                assert!(book.read_if_changed());
                run.undo();
                tell(&mut book, &mut said, &mut run);
                let saved = open();
                assert_eq!(saved.events().len(), 2);
                assert_eq!(continue_blocked(saved.events(), true, earlier), None);
                let played_fights = |saved: &Book| {
                    let fights = std::cell::RefCell::new(Vec::new());
                    let read = |run| {
                        fights.borrow_mut().push(run);
                        None
                    };
                    saved.hp_story(Some(played), |_| Uuid::nil(), read);
                    fights.into_inner()
                };
                assert_eq!(played_fights(&saved), [earlier]);
                run.redo();
                tell(&mut book, &mut said, &mut run);
                assert_eq!(last_play(open().events()), Some(run.id));
                assert_eq!(played_fights(&open()), [earlier, run.id]);
                assert_eq!(fs::read_to_string(&path).unwrap(), noted);
                fs::write(&path, words).unwrap();
                assert!(book.read_if_changed());
            }
            run.play(Command::End("Won".into()));
            tell(&mut book, &mut said, &mut run);
            run.path().unwrap().to_owned()
        };
        let (a, b) = (fight("A"), fight("B"));
        let mut book = open();
        let refused = |path: &Path, book: &mut Book| {
            let mut run = Run::open(path, campaign).unwrap();
            assert!(!run.undo_continues());
            run.unend(book);
            assert!(run.error.is_none() && run.ended() == run.continue_blocked.is_some());
            run.continue_blocked
        };
        assert_eq!(refused(&a, &mut book), Some(CONTINUE_LATER));
        assert_eq!(refused(&b, &mut book), None);
        assert_eq!(refused(&b, &mut Book::default()), Some(CONTINUE_NO_EVENT));

        let result = |book: &Book, run: &Run| {
            let mut events = book.events().iter();
            events
                .find(|event| event.run == Some(run.id))
                .unwrap()
                .result
                .clone()
        };
        let mut run = Run::open(&b, campaign).unwrap();
        let mut said = run.timeline_fact();
        run.unend(&mut book);
        tell(&mut book, &mut said, &mut run);
        assert_eq!(result(&book, &run), "Round 1");
        assert_eq!(
            run.outcome.as_str(),
            "Won",
            "the next End offers the last outcome"
        );
        assert_eq!(
            run.info(PathBuf::new(), None, true).standing,
            Standing::Unfinished
        );
        run.play(Command::Damage(1, 3));
        run.play(Command::End("Fled".into()));
        tell(&mut book, &mut said, &mut run);
        assert_eq!(result(&book, &run), "Fled, round 1");
        for step in ["end fight", "3 damage to Guard 2", "continue fight"] {
            assert_eq!(run.undo_label(), format!("Undo: {step}"));
            run.undo();
            tell(&mut book, &mut said, &mut run);
        }
        assert_eq!(
            run.info(PathBuf::new(), None, true).standing,
            Standing::Ended
        );
        assert_eq!(result(&book, &run), "Won, round 1");

        // Sync brings back an ending after Continue or Undo has saved the round.
        let path = temp.path().join(FILE);
        let ended = fs::read_to_string(&path).unwrap();
        let saved = fs::read(&b).unwrap();
        #[derive(Debug, PartialEq)]
        enum Way {
            Continue,
            UndoEnd,
            UndoEndThenUndoRedoContinue,
            Restart,
        }
        use Way::*;
        for way in [Continue, UndoEnd, UndoEndThenUndoRedoContinue, Restart] {
            let undo = matches!(way, UndoEnd | UndoEndThenUndoRedoContinue);
            let outcome = if undo { "Truce" } else { "Won" };
            let punctuated = format!("{outcome}.");
            for (old, automatic) in [
                (outcome, true),
                ("The orcs fled", false),
                (&punctuated, false),
            ] {
                for end in [None, Some(outcome), Some("Fled")] {
                    let mut book = open();
                    let mut run = Run::open(&b, campaign).unwrap();
                    let mut said = run.timeline_fact();
                    run.unend(&mut book);
                    tell(&mut book, &mut said, &mut run);
                    assert_eq!(result(&open(), &run), "Round 1");
                    if undo {
                        run.play(Command::End(outcome.into()));
                        tell(&mut book, &mut said, &mut run);
                        assert_eq!(result(&open(), &run), "Truce, round 1");
                        run.undo();
                        tell(&mut book, &mut said, &mut run);
                        assert_eq!(result(&open(), &run), "Round 1");
                        if way == UndoEndThenUndoRedoContinue {
                            run.undo();
                            tell(&mut book, &mut said, &mut run);
                            assert_eq!(result(&open(), &run), "Won, round 1");
                            run.redo();
                            tell(&mut book, &mut said, &mut run);
                            assert_eq!(result(&open(), &run), "Round 1");
                        }
                    }
                    if way != Continue {
                        run = Run::open(&b, campaign).unwrap();
                        book = open();
                        said = run.timeline_fact();
                    }
                    let (before, after) = ended.rsplit_once("Result: Won, round 1").unwrap();
                    let synced = format!("{before}Result: {old}, round 1{after}");
                    fs::write(&path, synced).unwrap();
                    assert!(book.read_if_changed());
                    assert_eq!(result(&book, &run), format!("{old}, round 1"));
                    while run.state().round < 2 {
                        run.play(Command::Next);
                    }
                    if let Some(words) = end {
                        run.play(Command::End(words.into()));
                    }
                    tell(&mut book, &mut said, &mut run);
                    let expected = if automatic {
                        end.map_or_else(
                            || "Round 2".to_owned(),
                            |words| format!("{words}, round 2"),
                        )
                    } else {
                        format!("{old}, round 1")
                    };
                    assert_eq!(result(&open(), &run), expected, "{way:?} {old} {end:?}");
                    fs::write(&b, &saved).unwrap();
                    fs::write(&path, &ended).unwrap();
                }
            }
        }

        // Another copy of Splat rules a long rest after B. The act reads the file first.
        let mut noted = open();
        noted.events_mut()[0].notes = "A note waiting to save".into();
        noted.touch();
        let mut other = open();
        other.add_long_rest(played);
        other.save();
        assert_eq!(refused(&b, &mut book), Some(CONTINUE_LATER));
        // The file changed under a note, so nobody can be sure which fight was played last.
        assert_eq!(refused(&b, &mut noted), Some(CONTINUE_DISK_CHANGED));
        assert_eq!(noted.events()[0].notes, "A note waiting to save");
        fs::write(
            temp.path().join(FILE),
            "---\ntimeline_version: [broken\n---\n",
        )
        .unwrap();
        assert_eq!(refused(&b, &mut book), Some(CONTINUE_NEEDS_TIMELINE));
    }

    #[test]
    fn keys_and_buttons_name_the_change_they_move() {
        use crate::design::{Acts, acts};
        #[derive(Default)]
        struct Page {
            acts: Acts<Self>,
            value: bool,
        }
        struct Desk {
            run: Run,
            other: Page,
        }
        impl Desk {
            #[track_caller]
            fn key(&mut self, redo: bool, name: &str) {
                let choices = [self.other.acts.next(redo), self.run.next_action(redo)];
                let next = choices.into_iter().flatten().max_by_key(|s| s.order);
                let next = next.expect(name);
                assert_eq!(next.label.as_str(), name);
                let refused = match next.owner.as_str() {
                    "day" => acts::undo(&mut self.other, |p| &mut p.acts, next.id),
                    _ => self.run.take_action(next.id),
                };
                assert_eq!(refused, None);
            }
        }
        let loot = Command::Loot(vec![loot::LootRoll {
            place: loot::place("encounter", 1),
            owner: "Ambush".into(),
            roll: gems("gems", None, "Ruby"),
            times: 1,
        }]);
        for (name, action) in [
            ("next turn", Command::Next),
            ("5 damage to Guard 2", Command::Damage(1, 5)),
            ("loot roll on gems for Ambush", loot),
        ] {
            let mut run = started();
            if matches!(action, Command::Loot(_)) {
                run.play(Command::End("Won".into()));
            }
            run.steps.clear();
            let mut desk = Desk {
                run,
                other: Page::default(),
            };
            let before = json(&desk.run);
            desk.run.play(action.clone());
            let after = json(&desk.run);
            assert_ne!(before, after, "{name}");
            desk.key(false, name);
            assert_eq!(json(&desk.run), before);
            desk.key(true, name);
            assert_eq!(json(&desk.run), after);
            for branch in [false, true] {
                desk.other.value = true;
                desk.other
                    .acts
                    .swap("day", "day", "Undo day", Redo::NoWords, |p| {
                        p.value = !p.value;
                        Ok(())
                    });
                assert_eq!(desk.run.undo_label(), format!("Undo: {name}"));
                desk.run.undo();
                assert!(json(&desk.run) == before && desk.other.value);
                if branch {
                    desk.run.play(action.clone());
                    assert_eq!(json(&desk.run), after);
                    desk.key(false, name);
                    assert!(json(&desk.run) == before && desk.other.value);
                }
                desk.key(true, name);
                assert!(json(&desk.run) == after && desk.other.value);
                // A restored step keeps its original place relative to the other page.
                if branch {
                    desk.key(false, name);
                    assert!(json(&desk.run) == before && desk.other.value);
                }
                let saved = json(&desk.run);
                desk.key(false, "day");
                assert!(!desk.other.value && json(&desk.run) == saved);
            }
        }
    }

    #[test]
    fn loot_rolls_after_the_end_and_keeps_each_lines_results_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        run.setup_details = format!(
            "Ash falls.\n\n## Loot\n\n- 30 gp\n- Roll 2× gems\n- Roll gems\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```"
        );
        for (row, loot) in [(1, "Iron key; Roll gems"), (2, "Silver comb; Roll gems")] {
            let overrides = Overrides {
                loot: Some(loot.into()),
                ..Overrides::default()
            };
            let base = Base::default();
            run.fixture_row(row).changes = Some(Changes { base, overrides });
        }
        assert!(!run.row(1).stat_changes());
        begin(&mut run);
        run.play(Command::Damage(1, 1000));
        assert!(run.row(1).loot_ready());
        run.play(Command::End("Won".into()));
        let open: Vec<_> = run.holders().into_iter().filter(|h| h.open).collect();
        let keys: Vec<_> = open.iter().map(|holder| holder.key.as_str()).collect();
        assert_eq!(
            keys,
            ["encounter", "slot1"],
            "not the creature that still stands"
        );
        let holders = run.holders();
        assert_eq!(run.unrolled(&holders).ready.len(), 3);

        let roll = |holder: &str, line, times, text: &str| loot::LootRoll {
            place: loot::place(holder, line),
            owner: holders
                .iter()
                .find(|h| h.key == holder)
                .unwrap()
                .name
                .clone(),
            roll: gems("gems", None, text),
            times,
        };
        let before = json(&run);
        run.play(Command::Loot(vec![roll("slot1", 1, 1, "Ruby")]));
        assert_eq!(run.undo_label(), "Undo: loot roll on gems for Guard 2");
        let first = json(&run);
        run.play(Command::Loot(vec![roll("slot2", 1, 1, "Sapphire")]));
        assert_eq!(run.undo_short(), ["loot roll on gems", " for Guard 3"]);
        let both = json(&run);
        run.undo();
        assert_eq!(json(&run), first);
        assert_eq!(
            run.redo_label().as_deref(),
            Some("Redo: loot roll on gems for Guard 3")
        );
        run.redo();
        assert_eq!(json(&run), both);
        run.undo();
        run.undo();
        assert_eq!(json(&run), before);
        run.play(Command::Loot(vec![
            roll("encounter", 1, 2, "Ruby"),
            roll("slot1", 1, 1, "Ruby"),
            roll("slot2", 1, 1, "Sapphire"),
        ]));
        assert_eq!(run.undo_label(), "Undo: 4 loot rolls");
        assert!(
            run.loot_markdown(&open)
                .contains("- Ruby\n- Ruby\n- gems (not rolled)")
        );
        // What the DM rolled for a creature that still stands is a reward, its item is not,
        // and Copy loot and Add rewards say the same lines.
        let copied = run.loot_markdown(&run.reward_holders());
        let copied: Vec<_> = copied
            .lines()
            .filter_map(|line| line.strip_prefix("- "))
            .collect();
        assert_eq!(run.rewards().loot, copied);
        assert!(copied.contains(&"Sapphire") && !copied.contains(&"Silver comb"));
        let again = run.apply(Command::Loot(vec![roll("encounter", 1, 1, "Ruby")]));
        assert!(again.is_err() && run.apply(Command::Next).is_err());
        run.undo();
        assert!(json(&run) == before && run.ended());

        // What the saved run gives the session note, read from its file.
        let campaign = stored(&mut run, dir.path());
        let read = splat_session_records::rewards::checked_rewards;
        let path = run.path().unwrap();
        assert!(read(path, campaign, Uuid::new_v4(), None).is_err());
        let rewards = read(path, campaign, run.id, None).unwrap();
        let gems = "gems (not rolled)";
        assert_eq!(
            rewards.loot,
            ["30 gp", "2 × gems (not rolled)", gems, "Iron key", gems]
        );
        let name = &run.row(1).name;
        let words = format!("XP 0. XP not known for {name}: enter an award here.");
        assert_eq!((rewards.not_rolled, rewards.xp_line()), (3, (words, 0, 1)));

        // After a close, Continue fight takes the ending away and leaves the loot.
        let mut run = close_and_reopen(&mut run, campaign);
        run.play(Command::Loot(vec![roll("encounter", 1, 2, "Ruby")]));
        let ended = json(&run);
        assert!(!run.undo_continues());
        run.play(Command::Continue);
        assert_eq!(
            (run.state().phase.clone(), run.state().loot.len()),
            (Phase::Running, 1)
        );
        run.undo();
        assert_eq!(json(&run), ended);
        assert_eq!(run.undo_label(), "Undo: 2 loot rolls on gems for Ambush");
        // A dead creature that leaves the fight still gives its loot and its XP. One that stood
        // gives what the DM rolled for it, and not its item.
        run.play(Command::Loot(vec![roll("slot2", 1, 1, "Sapphire")]));
        for (row, challenge) in [(1, "1"), (2, "2")] {
            with_field(&mut run, row, "splat_creature", "cr_text", challenge.into());
        }
        let (loot, downed) = (run.rewards().loot, run.rewards().downed);
        assert_eq!(downed, [(run.row(1).name.clone(), Some(200))]);
        assert!(loot.contains(&"Sapphire".into()) && !loot.contains(&"Silver comb".into()));
        run.play(Command::Continue);
        for row in [1, 2] {
            run.play(Command::Remove(row));
        }
        run.play(Command::End(String::new()));
        assert_eq!(run.rewards().loot, loot);
        assert_eq!(run.rewards().downed, downed);
        assert!(run.undo_continues() && run.last_log() == "Ended in round 1.");
    }

    fn group_of(name: &str, side: &str, members: Vec<(Entry, u64, Overrides)>) -> Arc<RunGroup> {
        let member = |(entry, count, overrides)| GroupMember {
            file: None,
            entry: Arc::new(entry),
            count,
            overrides,
        };
        Arc::new(RunGroup {
            side: side.into(),
            members: members.into_iter().map(member).collect(),
            ..RunGroup::empty(Uuid::new_v4(), format!("{name}.md"), name.into())
        })
    }

    pub(super) fn guard_group(name: &str, count: u64) -> Arc<RunGroup> {
        group_of(
            name,
            "enemies",
            vec![(creature(), count, Overrides::default())],
        )
    }

    fn mixed_group() -> Arc<RunGroup> {
        let plain = Overrides::default;
        group_of(
            "Mixed",
            "enemies",
            vec![(creature(), 1, plain()), (beast(), 2, plain())],
        )
    }

    fn changed(text: &str) -> Overrides {
        Overrides::parse(&serde_yaml_ng::from_str(text).unwrap()).unwrap()
    }

    fn beast() -> Entry {
        Entry::parse("beast.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Beast\nsplat_creature: {{type: beast}}\nsplat_stats:\n  max_hp: {{value: 40}}\n  armor_class: {{value: 12}}\n  initiative: {{value: -1}}\n  speed: {{value: 40}}\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap()
    }

    fn names(run: &Run, range: std::ops::Range<usize>) -> Vec<String> {
        run.rows()[range].iter().map(|p| p.name.clone()).collect()
    }

    fn totals(run: &Run, first: usize) -> Vec<i64> {
        run.rows()[first..]
            .iter()
            .map(|p| p.initiative.unwrap())
            .collect()
    }

    fn known(entry: Entry) -> Arc<RunCreature> {
        Arc::new(RunCreature {
            lower: entry.name.to_lowercase(),
            entry: Arc::new(entry),
            npc_stat: None,
            file: None,
            detail: String::new(),
        })
    }

    fn form(query: &str, hp: &str, total: &str) -> ad_hoc::AdHoc {
        ad_hoc::AdHoc {
            query: query.into(),
            hp: hp.into(),
            total: total.into(),
            ..Default::default()
        }
    }

    /// Unsent words are saved beside the fight and come back once, for the row and the file
    /// that they belong to.
    #[test]
    fn recovering_run_inputs_never_plays_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        let (first, second) = (run.row(0).key.clone(), run.row(1).key.clone());
        run.type_in(&first, Field::Tag, "Blue");
        run.type_in(&second, Field::Total, "25");
        run.type_in(&second, Field::Effect, "Invisible");
        run.type_in(&first, Field::Note, "Watch the door");
        run.type_in(&second, Field::Note, "Wait here");
        run.ad_hoc = form("", "12x", "8");
        let mut picked = known(creature());
        Arc::get_mut(&mut picked).unwrap().file = Some("North/Guard.md".into());
        run.ad_hoc.picked = Some(picked);
        run.outcome = "A truce".into();
        run.recover(&mut drafts);
        // The note reached the run file, and the new draft checkpoint never ran.
        run.play(Command::Note(0, "Watch the door".into()));
        let mut run = close_and_reopen(&mut run, campaign);
        drafts.restart();
        // With no live fight, the rail and review still identify the picked file.
        let key = run.arrival_key();
        let label = "new creature “Guard · North/Guard.md”";
        assert_eq!(
            FightDraft::pending_label(&drafts, &key).as_deref(),
            Some(label)
        );
        let review = FightDraft::review(None, Some(&drafts), &key).unwrap();
        assert_eq!(
            review.contents().1,
            "Guard · North/Guard.md\nHP: 12x\nInitiative: 8\nSide: Enemies"
        );
        let state = json(&run);
        run.recover(&mut drafts);
        assert_eq!(run.ad_hoc.draft_label(), label);
        assert_eq!(json(&run), state);
        let words = |run: &Run| {
            let fields = [Field::Tag, Field::Total, Field::Effect, Field::Note];
            let typed = |key: &str, field| run.typed(key, field).unwrap_or_default().to_owned();
            [&first, &second].map(|key| fields.map(|field| typed(key, field)))
        };
        // A short value need not survive a close.
        assert_eq!(
            words(&run),
            [["", "", "", ""], ["", "", "Invisible", "Wait here"]]
        );
        assert_eq!(
            (run.outcome.as_str(), run.ad_hoc.hp.as_str()),
            ("A truce", "12x")
        );

        run.ad_hoc.hp = "12".into();
        run.recover(&mut drafts);
        run.add_creature_from_form();
        run.undo();
        assert_eq!(run.ad_hoc.hp, "12");
        run.recover(&mut drafts);
        run.redo();
        let mut run = close_and_reopen(&mut run, campaign);
        drafts.restart();
        run.recover(&mut drafts);
        assert!(
            run.participant_count() == 4 && !run.ad_hoc.has_input(),
            "it joined once"
        );
        let original = run.path().unwrap().to_owned();
        run.save_as_new_run().unwrap();
        run.recover(&mut drafts);
        drafts.restart();
        for (path, expected, outcome) in [
            (&*original, "", ""),
            (run.path().unwrap(), "Wait here", "A truce"),
        ] {
            let mut run = Run::open(path, campaign).unwrap();
            run.recover(&mut drafts);
            assert_eq!(words(&run)[1][3], expected, "only the copy owns the draft");
            assert_eq!(run.outcome.as_str(), outcome);
        }

        // Sync restores an ending with the same ID. History can also Continue
        // directly, before the first poll has claimed the pending outcome.
        let path = run.path().unwrap();
        let mut sync = Run::open(path, campaign).unwrap();
        sync.play(Command::End("Fled".into()));
        sync.save().unwrap();
        let ending = fs::read(path).unwrap();
        for resume in [false, true] {
            let mut saved = drafts.clone();
            saved.restart();
            let mut restored = Run::open(path, campaign).unwrap();
            if resume {
                restored.play(Command::Continue);
            }
            let before = json(&restored);
            restored.recover(&mut saved);
            assert_eq!(
                restored.outcome.as_str(),
                "A truce",
                "Continue first: {resume}"
            );
            assert_eq!(words(&restored)[1][3], "Wait here");
            assert_eq!(json(&restored), before);
            assert_eq!(fs::read(path).unwrap(), ending);
        }
    }

    #[test]
    fn continue_keeps_an_ending_that_never_reached_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_owned();
        let key = format!("run/{}/outcome", run.id);
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        let mut sync = Run::open(&path, campaign).unwrap();
        sync.play(Command::Damage(0, 1));
        sync.save().unwrap();
        let outside = fs::read(&path).unwrap();

        let words = "They  accepted the terms";
        run.outcome = words.into();
        run.play(Command::End(words.into()));
        assert!(run.save().is_err());
        run.recover(&mut drafts);
        assert!(drafts.is_open(&key));
        run.play(Command::Continue);
        assert_eq!(run.state.phase, Phase::Running);
        run.recover(&mut drafts);
        assert!(drafts.is_open(&key), "Continue lost the unwritten ending");
        drop(run);
        drafts.restart();
        let mut resumed = Run::open(&path, campaign).unwrap();
        resumed.recover(&mut drafts);
        assert_eq!(resumed.outcome.as_str(), words);
        assert_eq!(json(&resumed), json(&sync));
        assert_eq!(fs::read(&path).unwrap(), outside);
    }

    #[test]
    fn continue_protects_a_saved_ending_until_the_next_write() {
        for replace_before_continue in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut run = started();
            let campaign = stored(&mut run, dir.path());
            let path = run.path().unwrap().to_owned();
            let key = format!("run/{}/outcome", run.id);
            let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
            let playing = fs::read(&path).unwrap();
            let words = "The envoy  escaped";
            run.outcome = words.into();
            run.play(Command::End(words.into()));
            run.save().unwrap();
            run.recover(&mut drafts);
            assert!(drafts.keys(&key).is_empty());
            drop(run);

            let mut run = Run::open(&path, campaign).unwrap();
            assert!(run.ended());
            if replace_before_continue {
                fs::write(&path, &playing).unwrap();
            }
            run.play(Command::Continue);
            assert_eq!(run.state.phase, Phase::Running);
            assert_eq!(run.outcome.as_str(), words);
            if !replace_before_continue {
                run.recover(&mut drafts);
                assert!(drafts.is_open(&key));
                fs::write(&path, &playing).unwrap();
            }
            assert!(run.save().is_err());
            run.recover(&mut drafts);
            assert!(drafts.is_open(&key), "Sync replaced the saved ending");
            drop(run);
            drafts.restart();
            let mut resumed = Run::open(&path, campaign).unwrap();
            let before = json(&resumed);
            resumed.recover(&mut drafts);
            assert_eq!(resumed.outcome.as_str(), words);
            assert_eq!(json(&resumed), before);
            assert_eq!(fs::read(&path).unwrap(), playing);
        }
    }

    #[test]
    fn undo_continue_keeps_the_outcome_edit_beside_the_saved_ending() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_owned();
        let key = format!("run/{}/outcome", run.id);
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        run.outcome = "Fled".into();
        run.recover(&mut drafts);
        run.play(Command::End("Fled".into()));
        run.recover(&mut drafts);
        assert!(drafts.is_open(&key), "End has yet to reach the file");
        run.save().unwrap();
        let ended = fs::read(&path).unwrap();
        // A crash after the run write leaves a matching checkpoint.
        let mut matching = drafts.clone();
        matching.restart();
        let mut reopened = Run::open(&path, campaign).unwrap();
        reopened.recover(&mut matching);
        assert!(matching.keys(&key).is_empty() && !reopened.has_inputs());
        run.recover(&mut drafts);
        run.play(Command::Continue);
        run.save().unwrap();
        run.recover(&mut drafts);
        assert_eq!(run.outcome.as_str(), "Fled");
        let offered = drafts.keys(&key);

        let playing = fs::read(&path).unwrap();
        let words = "A truce  at the ford";
        let other = run.row(1).key.clone();
        run.outcome = words.into();
        run.type_in(&other, Field::Note, "Keep the seal");
        run.recover(&mut drafts);
        assert!(drafts.is_open(&key));
        fs::write(&path, &ended).unwrap();
        run.undo();
        run.recover(&mut drafts);
        assert_eq!(
            run.retry_label(false).as_deref(),
            Some("Undo: continue fight")
        );
        assert_eq!(run.state.phase, Phase::Running);
        assert_eq!(run.outcome.as_str(), words);
        assert_eq!(fs::read(&path).unwrap(), ended);
        fs::write(&path, &playing).unwrap();
        run.undo();
        run.recover(&mut drafts);
        assert!(
            run.ended() && drafts.is_open(&key),
            "Undo Continue lost the new outcome"
        );
        assert_eq!(fs::read(&path).unwrap(), ended);
        let seen = FightDraft::review(Some(&run), Some(&drafts), &key).unwrap();
        assert_eq!(seen.contents().1, words);
        seen.discard(Some(&mut run), &mut drafts).unwrap();
        assert!(drafts.keys(&key).is_empty());
        run.redo();
        assert_eq!(run.state.phase, Phase::Running);
        run.outcome = "Newer unsent words".into();
        assert!(!seen.restore(Some(&mut run), &mut drafts));
        assert_eq!(run.outcome.as_str(), "Newer unsent words");
        run.outcome = "".into();
        run.undo();
        assert!(run.ended());
        assert!(seen.restore(Some(&mut run), &mut drafts));
        run.recover(&mut drafts);
        assert_eq!(run.typed(&other, Field::Note), Some("Keep the seal"));
        drop(run);
        assert_eq!(drafts.pending::<&str>(&key), Some(words));
        let mut loaded = Run::open(&path, campaign).unwrap();
        let unchanged = json(&loaded);
        loaded.recover(&mut drafts);
        assert_eq!(
            json(&loaded),
            unchanged,
            "recovery never submits the outcome"
        );
        assert_eq!(loaded.typed(&other, Field::Note), Some("Keep the seal"));
        loaded.play(Command::Continue);
        assert_eq!(loaded.outcome.as_str(), words);
        assert!(
            seen.discard(Some(&mut loaded), &mut drafts).is_none(),
            "now editable"
        );
        loaded.play(Command::End(words.into()));
        loaded.save().unwrap();
        // Direct Continue can precede recovery of the same checkpoint.
        let mut earlier = drafts.clone();
        earlier.restart();
        let mut continued = Run::open(&path, campaign).unwrap();
        continued.play(Command::Continue);
        continued.recover(&mut earlier);
        assert_eq!(continued.outcome.as_str(), words);
        assert!(earlier.is_open(&key));
        continued.save().unwrap();
        continued.recover(&mut earlier);
        assert!(earlier.keys(&key).is_empty());
        loaded.recover(&mut drafts);
        assert!(drafts.keys(&key).is_empty());
        assert_eq!(loaded.typed(&other, Field::Note), Some("Keep the seal"));
        assert!(offered.is_empty(), "the suggestion is already in the Log");
    }

    #[test]
    fn an_edited_arrival_survives_redo_and_recovery_without_joining_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        let picked = known(creature());
        run.ad_hoc = form("", "22", "+9");
        run.ad_hoc.picked = Some(picked.clone());
        run.ad_hoc.ac = "14".into();
        run.ad_hoc.side = Some("party".into());
        run.recover(&mut drafts);
        run.add_creature_from_form();
        assert_eq!(run.participant_count(), 4);
        run.recover(&mut drafts);
        run.undo();
        assert_eq!(
            run.ad_hoc.picked.as_ref().unwrap().entry.id,
            picked.entry.id
        );
        assert_eq!(run.ad_hoc.side(), "party");
        assert_eq!(run.ad_hoc.total, "+9");
        run.ad_hoc.hp = "23x".into();
        run.recover(&mut drafts);
        run.redo();
        assert_eq!(run.row(3).max_hp, Some(22));
        assert_eq!(run.ad_hoc.hp, "23x");
        // Close before the next draft checkpoint.
        let mut run = close_and_reopen(&mut run, campaign);
        drafts.restart();
        let before = json(&run);
        run.recover(&mut drafts);
        assert_eq!(json(&run), before);
        assert_eq!(run.ad_hoc.hp, "23x");
        assert_eq!(run.ad_hoc.ac, "14");
        assert_eq!(
            run.ad_hoc.picked.as_ref().unwrap().entry.id,
            picked.entry.id
        );
    }

    #[test]
    fn a_group_joins_in_its_place_and_undo_takes_it_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        run.play(Command::Next);
        run.fixture_state().random = Random::controlled([10, 4]);
        let before = json(&run);
        let (wave, id) = (guard_group("Wave", 2), run.row(0).key.clone());
        run.add_group(wave.clone(), None).unwrap();
        // They act this round, after the row whose turn it is.
        assert_eq!(
            (run.state().order.as_slice(), run.current()),
            (&[0, 1, 3, 4, 2][..], Some(1))
        );
        assert_eq!(names(&run, 3..5), ["Guard 4", "Guard 5"]);
        for p in &run.rows()[3..] {
            assert_eq!(
                (p.hp(), p.max_hp, p.initiative),
                (Some(20), Some(20), Some(12))
            );
            assert!(p.npc && p.present && p.side == "enemies" && p.key != id);
            let from = p.added_from.as_ref().unwrap();
            assert_eq!((from.group.as_str(), from.round), ("Wave", 1));
        }
        let log = run.last_log();
        assert!(log.contains("Wave") && log.contains("10 +2 = 12"), "{log}");
        assert!(run.group_summary(&wave).starts_with("Added in round 1 · "));
        let campaign = stored(&mut run, dir.path());
        let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(run.arrivals_in_run(), reopened.arrivals_in_run());
        assert!(run.arrivals_in_run().contains_key(&wave.id));

        // Undo takes no row away that has unsent words, also when it is not the first of its group.
        let key = run.row(4).key.clone();
        let joined = json(&run);
        for (field, what, show, place) in [
            (
                Field::Note,
                "Save or clear the note",
                "Show the note",
                (Panel::Record, RowFocus::Note),
            ),
            (
                Field::Effect,
                "Add or clear the effect",
                "Show the effect",
                (Panel::Conditions, RowFocus::OtherEffect),
            ),
        ] {
            run.type_in(&key, field, "Flank the door");
            run.select(0);
            run.undo();
            // The refusal has the way to the field.
            let choices = |run: &Run| run.notes().into_iter().flat_map(|note| note.choices);
            let (_, fix) = choices(&run).find(|(words, _)| words == show).unwrap();
            run.fix(fix);
            assert_eq!((run.page.selected, run.page.panel), (4, place.0));
            assert!(run.page.wants_row(&key, place.1), "{show}");
            let said = run.error.clone().unwrap();
            let why = format!("{what} for {} first.", run.row(4).shown_name());
            assert!(said.ends_with(&why), "{said}");
            assert_eq!(json(&run), joined);
            assert_eq!(run.typed(&key, field), Some("Flank the door"));
            run.take_typed(&key, field);
            assert!(
                choices(&run).all(|(words, _)| words != show),
                "nothing waits"
            );
        }
        run.error = None;
        run.select(4);
        run.syncs
            .insert(4, crate::combat_sync::CombatSync::default());
        run.sheet_for = Some(4);
        assert_eq!(run.undo_label(), "Undo: add Wave");
        run.undo();
        assert_eq!(json(&run), before);
        assert!(run.syncs().is_empty() && run.sheet_for.is_none());
        assert_eq!(
            (run.page.selected, run.undo_label().as_str()),
            (1, "Undo: next turn")
        );
        run.redo();
        assert_eq!(run.row(4).key, key);
        // A higher total waits for the next round, and each acts once a round, in place.
        run.add_group(guard_group("Early", 1), Some(18)).unwrap();
        let expected = [(1, 3), (1, 4), (1, 2), (2, 0), (2, 5), (2, 1)];
        assert_eq!(next_turns(&mut run, 6), expected);
        // The same group again is separate creatures with their own roll and HP.
        run.add_group(wave, None).unwrap();
        assert_eq!(names(&run, 6..8), ["Guard 7", "Guard 8"]);
        run.play(Command::Damage(3, 6));
        assert_eq!(
            (run.row(6).initiative, run.row(6).hp()),
            (Some(6), Some(20))
        );
        // One more of a changed creature has its changes.
        run.fixture_state().random = Random::controlled([3]);
        let scout = group_of(
            "Scouts",
            "enemies",
            vec![(creature(), 1, changed("{name: Scout, max_hp: {set: 30}}"))],
        );
        run.add_group(scout, Some(2)).unwrap();
        run.add_one_more(8);
        assert_eq!(names(&run, 8..10), ["Scout", "Scout 2"]);
        assert_eq!(run.undo_label(), "Undo: add Scout 2");
        assert_eq!(run.row(9).max_hp, Some(30));
        // A row with no maximum gives the one of the encounter.
        run.fixture_state().random = Random::controlled([3]);
        run.fixture_row(8).set_health(None, None).unwrap();
        run.add_one_more(8);
        assert_eq!(run.rows().last().unwrap().max_hp, Some(30));
        // The maximum that the DM typed in the row, also after a roll of the HP dice and when the stat
        // block has none.
        for typed in [35, 40] {
            let p = run.fixture_row(8);
            p.hp_by = start::HpBy::Rolled;
            if typed == 40 {
                let blank = Arc::make_mut(&mut p.definition);
                let stats = blank.fields.get_mut("splat_stats");
                let stats = stats.and_then(Value::as_mapping_mut).unwrap();
                assert!(stats.remove("max_hp").is_some());
                p.changes = None;
            }
            run.play(Command::Health(8, Some(5), Some(typed)));
            run.fixture_state().random = Random::controlled([3]);
            run.add_one_more(8);
            assert_eq!(run.error, None);
            let new = run.rows().last().unwrap();
            assert_eq!((new.hp(), new.max_hp), (Some(typed), Some(typed)));
        }
        run.play(Command::End("Won".into()));
        assert!(!run.takes_arrivals() && run.add_group(guard_group("Late", 1), Some(1)).is_err());

        // The menu of `Average HP` does not call a typed maximum one of the encounter.
        let mut run = started();
        run.play(Command::Health(1, Some(5), Some(35)));
        run.fixture_state().random = Random::controlled([3]);
        run.add_one_more(1);
        let last = run.rows().len() - 1;
        let why = start::creature_hp_refusal(run.state(), last, start::HpBy::Average);
        let name = &run.row(last).name;
        let set = format!("{name} has a maximum HP that was set by hand.");
        assert_eq!(why, Some(set));
    }

    #[test]
    fn an_arrival_tie_moves_before_its_whole_block_and_undo_keeps_the_turn() {
        let mut run = started();
        run.play(Command::Next);
        run.add_group(guard_group("First", 2), Some(15)).unwrap();
        next_turns(&mut run, 1);
        run.add_group(guard_group("Second", 2), Some(15)).unwrap();
        let before = json(&run);
        run.say_added(ON_RUN);
        let (said, words, press) = arrived(&run);
        assert!(
            said.ends_with(
                "entered by the DM. Tied with Guard 4 at 15, placed after. If you move Second, the turn comes next round."
            ),
            "they act after this turn: {said}"
        );
        assert_eq!(words, "Move Second before Guard 4");
        let info = Some(crate::design::Tone::Info);
        assert_eq!(run.added.of(ON_RUN).unwrap().attention, info);
        // Beside an Undo, the question is a line of its own.
        run.say_added("plan");
        let (done, tie) = (run.added.of("plan"), run.added.of("plan tie"));
        let (done, tie) = (done.unwrap(), tie.unwrap());
        assert!(done.undo.is_some() && done.offers.is_empty() && done.attention.is_none());
        assert_eq!((tie.attention, tie.offers[0].0.as_str()), (info, &*words));
        assert!(tie.words.starts_with("Tied with Guard 4 at 15"));
        press(&mut run);
        assert!(run.added.of("plan tie").is_none(), "the next step ends it");
        assert_eq!(
            (run.state().order.as_slice(), run.current()),
            (&[0, 1, 5, 6, 3, 4, 2][..], Some(3))
        );
        let result = run.added.of(ON_RUN).unwrap();
        let late = "Guard 6 and Guard 7 act next round.";
        assert!(result.words.ends_with(late), "{}", result.words);
        assert!(result.offers.is_empty() && run.notice.is_none());
        run.undo();
        assert_eq!(json(&run), before);
        assert!(
            run.apply(Command::MoveArrivalBefore(5, 2)).is_err(),
            "no tie"
        );
        // The tie is with a member who is present, and only who is tied moves.
        run.play(Command::Presence(5, false));
        run.add_group(guard_group("Third", 1), Some(15)).unwrap();
        run.say_added(ON_RUN);
        let (_, words, press) = arrived(&run);
        assert_eq!(words, "Move Third before Guard 7");
        press(&mut run);
        assert_eq!(
            (&run.error, run.state().order[4..7].contains(&7)),
            (&None, true)
        );
        run.initiative.grouping = Grouping::Individual;
        run.fixture_state().random = Random::controlled([18, 6, 15]);
        run.add_group(mixed_group(), None).unwrap();
        run.say_added(ON_RUN);
        let (said, words, _) = arrived(&run);
        assert_eq!(words, "Move Guard 9 before Guard 1");
        assert!(said.ends_with("If you move Guard 9, the turn comes next round."));
        // One Add can bring in players with separate rolls. Only those at 15 move.
        let mut setup = self::run();
        setup.play(Command::Initiative(0, Some(15)));
        let ids = std::array::from_fn::<_, 3, _>(|_| Uuid::new_v4());
        let members = ids
            .into_iter()
            .zip(["Ana", "Bex", "Cal"])
            .map(|(id, name)| {
                let mut entry = hero(id);
                entry.name = name.into();
                known(entry)
            });
        setup.party = Some(Arc::new(members.collect()));
        for (id, total) in ids.into_iter().zip(["15", "13", "15"]) {
            setup.type_in(&id.to_string(), Field::Total, total);
        }
        setup.add_missing_party(&ids, &Carry::default());
        let (_, words, press) = arrived(&setup);
        assert_eq!(words, "Move them before Guard 1");
        assert_eq!(setup.state().order, [0, 3, 5, 4, 1, 2]);
        press(&mut setup);
        assert_eq!(setup.state().order, [3, 5, 0, 4, 1, 2]);
        assert_eq!(setup.undo_label(), "Undo: move Ana and Cal before Guard 1");
        setup.undo();
        assert_eq!(setup.state().order, [0, 3, 5, 4, 1, 2]);
        // Where ties go by the roster, round 1 sorts them so, and Setup has no move.
        let mut setup = self::run();
        setup.initiative.roster_ties = true;
        setup.play(Command::Initiative(1, Some(15)));
        setup.add_group(guard_group("Late", 1), Some(15)).unwrap();
        setup.say_added(ON_RUN);
        assert!(setup.added.of(ON_RUN).unwrap().offers.is_empty());
        // In the fight, the DM's move outlives Undo and Redo of other acts.
        let mut run = started();
        run.initiative.roster_ties = true;
        run.add_group(guard_group("Late", 1), Some(15)).unwrap();
        run.say_added(ON_RUN);
        arrived(&run).2(&mut run);
        for act in [Command::Next, Command::Initiative(2, Some(12))] {
            run.play(act);
            run.undo();
            assert_eq!(run.state().order, [0, 3, 1, 2]);
        }
        run.play(Command::Initiative(1, Some(5)));
        run.undo();
        assert_eq!(run.state().order, [0, 3, 1, 2]);
        run.undo();
        assert_eq!(run.state().order, [0, 1, 3, 2]);
        run.redo();
        assert_eq!(run.state().order, [0, 3, 1, 2]);
    }

    #[test]
    fn names_in_a_fight_never_match_and_a_lone_name_stays_plain() {
        let named = |members| {
            let mut run = Run::new(
                Uuid::new_v4(),
                "One".into(),
                rows_of([beast()]),
                String::new(),
            )
            .unwrap();
            run.add_group(group_of("Pack", "enemies", members), Some(3))
                .unwrap();
            run.rows()
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>()
        };
        let plain = Overrides::default;
        let rival = |name: &str| changed(&format!("{{name: {name}}}"));
        assert_eq!(
            named(vec![(beast(), 2, plain())]),
            ["Beast", "Beast 2", "Beast 3"]
        );
        assert_eq!(named(vec![(creature(), 1, plain())]), ["Beast", "Guard"]);
        assert_eq!(
            named(vec![(creature(), 2, rival("Rival"))]),
            ["Beast", "Rival 1", "Rival 2"]
        );
        let clash = named(vec![
            (creature(), 2, rival("Rival")),
            (creature(), 1, rival("Rival 2")),
        ]);
        assert_eq!(
            clash
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            4,
            "{clash:?}"
        );
        // An NPC joins under their own name with that stat block.
        let mut npc = creature();
        npc.name = "Ashori Deepcut".into();
        let mut run = run();
        run.add_entry_to_fight(Arc::new(creature()), Some(&npc))
            .unwrap();
        let p = run.row(3);
        assert_eq!(
            (p.name.as_str(), p.definition.name.as_str()),
            ("Ashori Deepcut", "Guard")
        );
        assert!(p.named_stat_block() && !p.stat_changes());
        let why = run
            .add_entry_to_fight(Arc::new(creature()), Some(&npc))
            .unwrap_err();
        assert_eq!(why, "Ashori Deepcut is already in this fight.");
        assert_eq!(run.rows().len(), 4);
        // An NPC with the numbers of a hero, by hand or linked, is no second player.
        for fields in [&["splat_party", "splat_character"][..], &["splat_external"]] {
            let mut hero = creature();
            for field in fields {
                hero.fields.insert((*field).into(), "dndbeyond:1".into());
            }
            npc.id = Uuid::new_v4();
            run.add_entry_to_fight(Arc::new(hero), Some(&npc)).unwrap();
            let p = run.rows().last().unwrap();
            assert_eq!(
                (is_player(p), p.max_hp),
                (false, run.row(3).max_hp),
                "{fields:?}"
            );
        }
    }

    #[test]
    fn a_new_groups_initiative_follows_the_campaigns_rule() {
        use Grouping::*;
        // The dice, and the totals of the Guard and the two Beasts that join.
        for (grouping, dice, expected) in [
            (Individual, &[10, 6, 15][..], [12, 5, 14]),
            (Identical, &[10][..], [12, 12, 12]),
            (BySide, &[][..], [20, 20, 20]),
            (Explicit, &[10][..], [12, 12, 12]),
        ] {
            let mut run = started();
            run.initiative.grouping = grouping;
            run.fixture_state().random = Random::controlled(dice.iter().copied());
            run.add_group(mixed_group(), None).unwrap();
            assert_eq!(totals(&run, 3), expected, "{grouping:?}");
            run.add_group(mixed_group(), Some(17)).unwrap();
            assert_eq!(
                totals(&run, 6),
                [17; 3],
                "a typed total uses no dice: {grouping:?}"
            );
            assert!(run.last_log().contains("entered by the DM"));
        }
        // One creature by hand: the line has the total and how it came. Its row is new until the
        // next step, and the Run page has the fight's own Undo.
        for (total, line) in [(None, "joins at 9 (7 + 2)."), (Some(4), "joins at 4.")] {
            let mut run = started();
            run.fixture_state().random = Random::controlled([7]);
            let join = Command::Join(guard_group("Guard", 1), total, Joins::Creature);
            assert!(run.arrives(ON_RUN, join));
            let row = run.rows().len() - 1;
            let line = format!("{} {line}", run.row(row).name);
            assert_eq!(*run.last_log(), line);
            let act = run.added.of(ON_RUN).unwrap();
            assert!(
                act.words.starts_with(&line) && act.undo.is_none(),
                "{}",
                act.words
            );
            assert!(run.just_joined(row) && !run.just_joined(0));
            run.play(Command::Damage(0, 1));
            assert!(!run.just_joined(row) && run.added.is_empty());
        }
        // By side, each member joins its own side, and a side with no total rolls once.
        let mut run = started();
        run.initiative.grouping = BySide;
        run.fixture_state().random = Random::controlled([6]);
        let plain = Overrides::default;
        let members = vec![
            (creature(), 1, plain()),
            (beast(), 1, plain()),
            (creature(), 1, changed("{side: enemies}")),
        ];
        run.add_group(group_of("Split", "rivals", members), None)
            .unwrap();
        assert_eq!(totals(&run, 3), [8, 8, 20]);
        assert!(run.last_log().contains("Joins enemies at\u{a0}20"));
        // A later roll in Setup keeps each arrival as one roll, apart from the others.
        for grouping in [Identical, Explicit] {
            let mut run = super::tests::run();
            run.add_group(mixed_group(), Some(1)).unwrap();
            run.add_group(mixed_group(), Some(2)).unwrap();
            for row in 0..3 {
                run.fixture_row(row).npc = false;
            }
            run.fixture_state().random = Random::controlled([8, 11]);
            run.play(Command::RollNpcs(grouping));
            assert_eq!(totals(&run, 3), [10, 10, 10, 13, 13, 13], "{grouping:?}");
        }
        // A creature's own choice covers the rows of its stat block, whatever brought them.
        let mut run = super::tests::run();
        let mixed = mixed_group();
        run.add_group(mixed.clone(), Some(5)).unwrap();
        run.add_group(mixed, Some(6)).unwrap();
        run.play(Command::InitiativeBy(4, start::InitiativeBy::Score));
        assert_eq!(totals(&run, 3), [5, 9, 9, 6, 9, 9]);
        // A score belongs to the row even when a roll belongs to the arrival.
        run.play(Command::Bonus(5, Some(5)));
        let before = json(&run);
        run.play(Command::InitiativeBy(5, start::InitiativeBy::Score));
        assert_eq!(totals(&run, 3), [5, 9, 15, 6, 9, 9]);
        assert_eq!(run.undo_label(), "Undo: initiative by score for 4 × Beast");
        run.undo();
        assert_eq!(json(&run), before);
        run.redo();
        run.play(Command::RollNpcs(Individual));
        assert_eq!(
            [4, 5, 7, 8].map(|i| run.row(i).initiative.unwrap()),
            [9, 15, 9, 9]
        );
        run.fixture_state().random = Random::controlled([8, 11]);
        run.play(Command::InitiativeBy(5, start::InitiativeBy::Roll));
        assert_eq!(
            [4, 5, 7, 8].map(|i| run.row(i).initiative.unwrap()),
            [7, 7, 10, 10]
        );
    }

    #[test]
    fn undo_returns_only_the_total_that_the_group_took() {
        let mut run = started();
        let wave = guard_group("Wave", 2);
        let other = guard_group("Wave", 1);
        let key = wave.id.to_string();
        let second = other.id.to_string();
        run.groups = Some(Arc::new(vec![wave.clone(), other]));
        run.type_in(&key, Field::Total, "+12");
        run.add_group_from_panel(wave.id);
        assert_eq!(run.typed(&key, Field::Total), None);
        run.type_in(&second, Field::Total, "4x");
        run.undo();
        assert_eq!(run.typed(&key, Field::Total), Some("+12"));
        assert_eq!(run.typed(&second, Field::Total), Some("4x"));
        run.redo();
        assert_eq!(run.typed(&key, Field::Total), None);
        run.undo();
        run.type_in(&key, Field::Total, "7");
        run.redo();
        assert_eq!(run.row(3).initiative, Some(12));
        run.undo();
        assert_eq!(run.typed(&key, Field::Total), Some("7"));
        run.add_group_from_panel(wave.id);
        run.undo();
        assert_eq!(run.take_typed(&key, Field::Total).as_deref(), Some("7"));
        run.redo();
        run.undo();
        assert_eq!(run.typed(&key, Field::Total), None);
        assert_eq!(run.typed(&second, Field::Total), Some("4x"));

        // A prepared group carries its file clue even after the next step and a restart.
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let [north, south] = ["North", "South"].map(|folder| {
            let mut group = guard_group("Watch", 2);
            Arc::make_mut(&mut group).path = format!("{folder}/Watch.md");
            group
        });
        run.groups = Some(Arc::new(vec![north.clone(), south]));
        let total = run.row(2).initiative;
        run.add_group(north, total).unwrap();
        run.say_added("plan");
        let clue = "Watch · North";
        assert!(run.last_log().contains(clue));
        assert!(run.added.of("plan").unwrap().words.contains(clue));
        let tie = run.added.of("plan tie").unwrap();
        assert!(tie.offers[0].0.contains(clue));
        run.play(Command::Next);
        let reopened = close_and_reopen(&mut run, campaign);
        assert!(reopened.state().log.iter().any(|line| line.contains(clue)));
        assert_eq!(reopened.row(3).added_from.as_ref().unwrap().group, clue);
    }

    #[test]
    fn a_group_that_cannot_join_leaves_the_run_as_it_was() {
        let mut run = started();
        run.initiative.grouping = Grouping::Individual;
        let mut stray = (*guard_group("Stray", 1)).clone();
        stray.problem = Some("Member 1: this creature is unavailable.".into());
        let mut no_hp = creature();
        no_hp.fields.clear();
        let given = vec![(no_hp.clone(), 1, changed("{max_hp: {set: 9}}"))];
        let given = group_of("Given", "enemies", given);
        let empty = group_of("Empty", "enemies", Vec::new());
        assert_eq!(run.group_blank_initiative(&empty).placeholder(), "Roll");
        let refused = [
            (Arc::new(stray), Some(4), "unavailable"),
            (empty, Some(4), "no members"),
            (
                group_of("NoHp", "enemies", vec![(no_hp, 1, Overrides::default())]),
                Some(4),
                "no maximum HP",
            ),
            (given.clone(), None, "no initiative bonus"),
            // The first die can be used before the second roll fails.
            (guard_group("No dice", 2), None, "controlled die face"),
        ];
        run.fixture_state().random = Random::controlled([7]);
        for (group, total, words) in refused {
            let before = (json(&run), run.step_count());
            let error = run.add_group(group, total).unwrap_err();
            assert!(error.contains(words), "{error}");
            assert_eq!((json(&run), run.step_count()), before, "{words}");
        }
        run.add_group(given, Some(4)).unwrap();
        assert_eq!(run.row(3).hp(), Some(9));

        // Only the leaders of rolls need bonuses. A side already in the fight joins its total.
        let mut untrained = creature();
        untrained.fields.clear();
        let no_bonus = (untrained, 1, changed("{max_hp: {set: 9}}"));
        let guard = (creature(), 1, Overrides::default());
        let members = vec![guard.clone(), no_bonus.clone()];
        let pair = group_of("Pair", "enemies", members);
        let other_way = group_of("Pair", "enemies", vec![no_bonus.clone(), guard]);
        let split = group_of(
            "Split",
            "rivals",
            vec![(creature(), 1, changed("{side: enemies}")), no_bonus],
        );
        use Grouping::*;
        for (group, grouping, hint) in [
            (&pair, Individual, "Total"),
            (&other_way, Individual, "Total"),
            (&pair, Identical, "Roll"),
            (&other_way, Identical, "Total"),
            (&pair, Explicit, "Roll"),
            (&other_way, BySide, "Side"),
            (&split, BySide, "Total"),
        ] {
            let mut run = started();
            run.initiative.grouping = grouping;
            assert_eq!(
                run.group_blank_initiative(group).placeholder(),
                hint,
                "{grouping:?}"
            );
            assert_eq!(run.group_waits(group).is_some(), hint == "Total");
            if hint == "Total" {
                run.type_in(&group.id.to_string(), Field::Total, "11");
                assert_eq!(run.group_waits(group), None);
            }
            run.add_group(group.clone(), (hint == "Total").then_some(11))
                .unwrap();
            let totals = totals(&run, 3);
            assert_eq!(totals[0], totals[1]);
            if hint == "Side" {
                assert_eq!(totals, [20, 20]);
            }
        }
    }

    #[test]
    fn a_creature_made_up_at_the_table_joins_and_stays_in_the_saved_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_owned();
        let blocked = |run: &mut Run, form| {
            run.ad_hoc = form;
            run.creature_add().blocked().unwrap_or_default()
        };
        let with = |count: &str, ac: &str| ad_hoc::AdHoc {
            count: count.into(),
            ac: ac.into(),
            ..form("  Ghost of the Mill ", "22", "9")
        };
        for (form, words) in [
            (form("", "", ""), "Find or name"),
            (form("Ghost", "", ""), "Type its HP"),
            (form("Ghost", "0", ""), "HP must be"),
            (form("Ghost", "5", "1.5"), "whole number"),
            (form(&"é".repeat(121), "5", ""), "120"),
            (with("0", ""), "Count must be"),
            (with("", "1001"), "AC must be"),
        ] {
            let said = blocked(&mut run, form);
            assert!(said.contains(words), "{said}");
            run.add_creature_from_form();
            assert_eq!(run.participant_count(), 3);
        }
        assert_eq!(blocked(&mut run, form(&"é".repeat(120), "5", "−3")), "");
        // The file changed outside: the form stays, and a press on the file as it was adds it.
        run.ad_hoc = with("2", "14");
        let file = fs::read(&path).unwrap();
        fs::write(&path, b"outside").unwrap();
        run.add_creature_from_form();
        assert!(run.has_disk_conflict() && run.participant_count() == 3);
        assert!(run.ad_hoc.query == "  Ghost of the Mill " && run.ad_hoc.total == "9");
        fs::write(&path, file).unwrap();
        run.add_creature_from_form();
        assert!(!run.ad_hoc.has_input());
        assert_eq!(run.undo_label(), "Undo: add 2 × Ghost of the Mill");
        let reopened = Run::open(&path, campaign).unwrap();
        assert_eq!(
            names(&reopened, 3..5),
            ["Ghost of the Mill 1", "Ghost of the Mill 2"]
        );
        for p in &reopened.rows()[3..] {
            assert_eq!(
                (hp_of(p), p.max_hp, p.armor_class),
                ((Some(22), 0), Some(22), Some(14))
            );
            assert_eq!((p.initiative, p.side.as_str()), (Some(9), "enemies"));
            assert!(p.changes.is_none() && p.added_from.as_ref().unwrap().group.is_empty());
        }
        run.undo();
        assert_eq!(run.participant_count(), 3);
        let check_form = |run: &Run| {
            let form = &run.ad_hoc;
            assert_eq!(form.query, "  Ghost of the Mill ");
            assert_eq!(
                (&*form.hp, &*form.ac, &*form.count, &*form.total),
                ("22", "14", "2", "9")
            );
        };
        check_form(&run);
        run.redo();
        assert!(!run.ad_hoc.has_input());
        run.undo();
        check_form(&run);
        run.ad_hoc.reset_overrides();
        run.redo();
        run.undo();
        assert_eq!(run.ad_hoc.query, "  Ghost of the Mill ");
        assert!(!run.ad_hoc.has_overrides(), "the explicit reset stays");
        // By side, it takes its side's total with no roll.
        run.initiative.grouping = Grouping::BySide;
        run.ad_hoc = form("Ghost", "5", "");
        assert_eq!(run.creature_add().blank.placeholder(), "Side");
        run.add_creature_from_form();
        assert_eq!(run.row(3).initiative, Some(20));
    }

    #[test]
    fn the_same_guard_can_be_two_people_but_each_person_joins_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        let campaign = stored(&mut run, dir.path());
        let guard = creature();
        let mut rook = creature();
        rook.name = "Rook".into();
        let mut tam = creature();
        tam.name.clone_from(&rook.name);
        let mut picked = known(rook.clone());
        Arc::get_mut(&mut picked).unwrap().npc_stat = Some(guard.clone());
        run.creatures = Arc::new(ad_hoc::RunCreatures::new(vec![picked]));
        run.pick_creature(rook.id);
        run.ad_hoc.total = "12".into();
        run.add_creature_from_form();
        assert_eq!(run.row(3).name, "Rook");
        assert_eq!(run.arrivals_in_run().get(&rook.id), Some(&(3, Some(12))));
        run.add_entry_to_fight(Arc::new(guard.clone()), Some(&tam))
            .unwrap();
        assert_eq!(run.undo_label(), "Undo: add Rook 2");
        let mut run = close_and_reopen(&mut run, campaign);
        assert_eq!(run.arrivals_in_run()[&rook.id].0, 3);
        assert_eq!(run.arrivals_in_run()[&tam.id].0, 4);
        assert!(!run.arrivals_in_run().contains_key(&guard.id));
        assert!(
            run.add_entry_to_fight(Arc::new(guard), Some(&rook))
                .is_err()
        );
        // The catalogue has not loaded again. Ctrl+G still offers both people.
        for (index, id) in [(3, rook.id), (4, tam.id)] {
            let key = arrivals::Arrival::Creature(id);
            for words in ["", "rook"] {
                let found = run.find_arrivals(words);
                let at = found.position(&run, key).unwrap();
                assert_eq!(found.key(&run, at), Some(key));
            }
            run.show_arrivals();
            run.pick_creature(id);
            assert_eq!(run.page.selected, index);
            assert_eq!(run.page.panel, Panel::Reference);
            assert!(run.one_more(index).is_err());
        }
        run.play(Command::Remove(3));
        assert!(!run.arrivals_in_run().contains_key(&rook.id));
        assert_eq!(run.arrivals_in_run()[&tam.id].0, 4);
        run.undo();
        assert_eq!(run.arrivals_in_run()[&rook.id].0, 3);
        assert_eq!(run.arrivals_in_run()[&tam.id].0, 4);

        // A name is an identity, even without a stat block. Two real sources can
        // have the same name as the person, so comparing names is not enough.
        for mut fight in [self::run(), started()] {
            fight.ad_hoc = form("Rook", "9", "12");
            fight.ad_hoc.npc = Some(rook.id);
            fight.add_creature_from_form();
            let made = fight.row(3);
            assert!(!made.named_stat_block());
            assert_eq!(fight.arrivals_in_run()[&rook.id].0, 3);
            assert!(fight.one_more(3).is_err());
            let mut namesake = creature();
            namesake.name = "Rook".into();
            fight
                .add_entry_to_fight(Arc::new(namesake), Some(&tam))
                .unwrap();
            assert!(fight.row(4).named_stat_block());
        }

        // A Setup saved with two turns for the same World note needs repair.
        let definition = run.row(3).definition.clone();
        run.fixture_state().participants[4].definition = definition;
        let why = run.apply(Command::Begin).unwrap_err();
        assert_eq!(
            why,
            format!("{} is already in this fight.", run.row(4).name)
        );
        run.apply(Command::Remove(4)).unwrap();
        assert!(
            run.setup_blocked()
                .is_none_or(|why| !why.contains("already"))
        );
    }

    #[test]
    fn a_creature_found_in_the_campaign_keeps_its_values_unless_the_dm_types_others() {
        let mut run = started();
        let mut wolf = creature();
        wolf.name = "Wolf".into();
        run.creatures = Arc::new(ad_hoc::RunCreatures::new(vec![known(wolf.clone())]));
        // The same number that the stat block has is no change.
        for (row, (hp, ac)) in [("", ""), ("20", "16"), ("31", "9")]
            .into_iter()
            .enumerate()
        {
            run.pick_creature(wolf.id);
            (run.ad_hoc.hp, run.ad_hoc.ac) = (hp.into(), ac.into());
            run.add_creature_from_form();
            let p = run.row(3 + row);
            let max = if hp == "31" { 31 } else { 20 };
            assert_eq!((p.max_hp, p.changes.is_some()), (Some(max), hp == "31"));
            if let Some(changes) = &p.changes {
                assert_eq!(changes.base.max_hp, Some(20), "it shows what it replaced");
            }
        }
        // Lookup's Add to fight is the same step with no typed values.
        assert_eq!(run.add_to_fight_reason(&wolf), None);
        run.add_entry_to_fight(Arc::new(wolf.clone()), None)
            .unwrap();
        assert_eq!(
            (run.row(6).max_hp, run.undo_label().as_str()),
            (Some(20), "Undo: add Wolf 4")
        );
        wolf.fields.clear();
        let reason = run
            .add_entry_to_fight(Arc::new(wolf.clone()), None)
            .unwrap_err();
        assert!(reason.contains("Find it in Add to fight"), "{reason}");
        run.ad_hoc.picked = Some(known(wolf));
        assert!(
            run.creature_add()
                .blocked()
                .unwrap()
                .contains("no maximum HP")
        );
        assert_eq!(run.participant_count(), 7);
        // A search shows the whole name first, then names that start with it.
        let named = |name: &str| {
            let mut entry = creature();
            entry.name = name.into();
            known(entry)
        };
        let all = ["Cinder Wolf", "Dire Wolf", "Wolf Spider", "Wolf", "Bat"].map(named);
        let creatures = ad_hoc::RunCreatures::new(all.into());
        let matches = creatures.find("wolf");
        let found = matches
            .places()
            .map(|at| creatures.rows()[at].lower.clone());
        let found = Vec::from_iter(found);
        assert_eq!(found, ["wolf", "wolf spider", "cinder wolf", "dire wolf"]);
    }

    #[test]
    fn an_arrival_search_counts_groups_and_creatures_without_reading_each_match() {
        use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};
        let mut run = started();
        let sample = creature();
        let reads = [2_500, 10_000].map(|size| {
            let groups = (0..size).map(|at| {
                let name = format!("Night Watch {at}");
                let mut group = RunGroup::empty(Uuid::new_v4(), format!("{name}.md"), name);
                if at == 1 {
                    group.encounter = Some(run.source);
                }
                Arc::new(group)
            });
            let groups: Vec<_> = groups.collect();
            run.planned = Revised::new(Arc::new([groups[0].id].into()));
            run.groups = Some(Arc::new(groups));
            let creatures = (0..size).map(|at| {
                let mut entry = sample.clone();
                entry.id = Uuid::new_v4();
                entry.name = format!("Watch Guard {at}");
                known(entry)
            });
            run.creatures = Arc::new(ad_hoc::RunCreatures::new(creatures.collect()));
            run.refresh_arrivals();
            let id = |at: usize| run.groups.as_ref().unwrap()[at].id;
            let [plan, own, other] = [0, 1, 2].map(id);
            for picked in [other, own, plan] {
                assert!(run.pick_group(picked));
                assert_eq!(run.arrival_offer.picks, [other]);
            }
            let groups = run.groups.as_ref().unwrap();
            let group = |at: usize| arrivals::Arrival::Group(groups[at].id);
            let creature =
                |at: usize| arrivals::Arrival::Creature(run.creatures.rows()[at].entry.id);
            let blank = run.find_arrivals("");
            assert_eq!(blank.key(&run, 0), Some(group(1)));
            assert_eq!(blank.key(&run, 1), Some(group(0)));
            assert_eq!(blank.position(&run, group(1)), Some(0));
            assert_eq!(blank.position(&run, group(2)), None);
            ["w", "wa", "watch"].map(|words| {
                POSTINGS_READ.set(0);
                NAMES_TESTED.set(0);
                let found = run.find_arrivals(words);
                assert_eq!(found.divider(), Some(2));
                assert_eq!(found.count(), size * 2);
                for (row, key) in [
                    (0, group(0)),
                    (1, group(1)),
                    (2, creature(0)),
                    (size + 1, creature(size - 1)),
                    (size + 2, group(2)),
                    (2 * size - 1, group(size - 1)),
                ] {
                    assert_eq!(found.key(&run, row), Some(key));
                    assert_eq!(found.position(&run, key), Some(row));
                }
                (POSTINGS_READ.get(), NAMES_TESTED.get())
            })
        });
        assert!(
            reads
                .iter()
                .flatten()
                .all(|&(places, names)| (12..=40).contains(&places) && names == 0),
            "places and names for six arrival rows and their positions at both sizes: {reads:?}"
        );
    }

    /// What a group makes the fight: each member counts on its own side, against the levels of
    /// the saved sheets and not the run's copies.
    #[test]
    fn arrivals_weigh_each_member_on_its_side_against_the_saved_levels() {
        use crate::difficulty::Word;
        let with = |field: &str, value: &str| {
            let mut entry = creature();
            entry.id = Uuid::new_v4();
            let value = serde_yaml_ng::from_str(value).unwrap();
            entry.fields.insert(field.into(), value);
            entry
        };
        let cr1 = with("splat_creature", "{type: humanoid, cr_text: '1'}");
        let cr5 = with("splat_creature", "{type: humanoid, cr_text: '5'}");
        let heroes: Vec<_> = (0..5)
            .map(|_| with("splat_character", "{level: 3}"))
            .collect();
        let mut rows = rows_of(heroes.iter().cloned().chain(vec![cr1.clone(); 3]));
        for p in &mut rows[..5] {
            p.side = "party".into();
        }
        let mut run = Run::new(Uuid::new_v4(), "Ambush".into(), rows, String::new()).unwrap();
        let plain = Overrides::default;
        let one = |entry: &Entry, overrides| (entry.clone(), 1, overrides);
        let mixed = vec![one(&cr1, plain()), one(&cr5, changed("{side: party}"))];
        let mixed = group_of("Mixed", "enemies", mixed);
        let allies = group_of("Watch Detail", "party", vec![one(&cr1, plain())]);
        let scale = Arc::new(crate::difficulty::Scale {
            budgets: Some(crate::difficulty::builtin_budgets()),
            party: heroes.iter().map(|hero| (hero.id, Some(4))).collect(),
            stated: None,
        });
        let read = |run: &mut Run, groups: &[&Arc<RunGroup>], scale: &Arc<_>| {
            let groups = groups.iter().map(|group| Arc::clone(group)).collect();
            run.set_reads(Revised::new(()).revision(), &Arc::new(groups), scale);
        };
        let rated = |run: &Run, group: &RunGroup| {
            let (fight, adds) = run.weigh_with(group).unwrap();
            let rating = fight.rating.unwrap();
            (rating.word, rating.xp, rating.budgets[0], adds)
        };
        read(&mut run, &[&mixed], &scale);
        assert_eq!(rated(&run, &mixed), (Word::Low, 800, 1250, 200));
        assert_eq!(rated(&run, &allies), (Word::Low, 600, 1250, 0));
        let preview = |run: &Run, group: &RunGroup, adds: u64| {
            let (line, hint) = run.fight_after(group);
            let amount = format!("Adds {} XP", grouped_number(adds));
            assert!(line.contains(&amount), "{line}");
            assert!(hint.contains(&amount), "{hint}");
        };
        preview(&run, &mixed, 200);
        preview(&run, &allies, 0);
        let foes = vec![one(&cr1, plain()), one(&creature(), plain())];
        let partial = group_of("Patrol", "enemies", foes);
        let (line, hint) = run.fight_after(&partial);
        for words in [line, hint] {
            assert!(words.contains("Adds at least 200 XP"), "{words}");
        }
        run.fixture_row(0).present = false;
        assert_eq!(rated(&run, &mixed).2, 1000);
        run.fixture_row(0).present = true;

        // A neutral group adds no XP. The run keeps the sides that a group brought, whatever
        // the reusable group says later, until Undo.
        let watch = vec![one(&cr5, plain()), one(&cr1, changed("{side: rivals}"))];
        let mut watch = group_of("Watch", "watch", watch);
        Arc::make_mut(&mut watch).sides.set("watch", false);
        let xp = |run: &Run, group: &RunGroup| {
            let (fight, adds) = run.weigh_with(group).unwrap();
            (fight.xp, adds)
        };
        assert_eq!(xp(&run, &watch), (800, 200));
        run.add_group(watch.clone(), Some(14)).unwrap();
        assert_eq!(xp(&run, &allies), (800, 0));
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        Arc::make_mut(&mut watch).sides.set("watch", true);
        Arc::make_mut(&mut watch).sides.set("rivals", false);
        read(&mut reopened, &[&watch], &scale);
        assert_eq!(xp(&reopened, &watch), (1000, 200));
        preview(&reopened, &watch, 200);
        run.undo();
        assert_eq!(xp(&run, &watch), (2400, 1800));
        preview(&run, &watch, 1800);

        // What is not known is named, and gives no word.
        let missing = |run: &Run| {
            let (fight, _) = run.weigh_with(&mixed).unwrap();
            assert!(fight.rating.is_none());
            fight.missing.unwrap().words()
        };
        let level = format!("Level not known: {}", run.row(0).name);
        let mut lost = (*scale).clone();
        lost.party.insert(heroes[0].id, None);
        read(&mut run, &[&mixed], &Arc::new(lost));
        assert_eq!(missing(&run), Some(level));
        read(&mut run, &[&mixed], &scale);
        run.ad_hoc = form("Ghost of the Mill", "5", "3");
        run.add_creature_from_form();
        assert_eq!(
            missing(&run).as_deref(),
            Some("XP not known: Ghost of the Mill")
        );
    }

    #[test]
    fn each_override_reaches_the_participant_and_the_saved_run() {
        let slot = |text: &str, starting: &str| {
            let starting = serde_yaml_ng::from_str(starting).unwrap();
            let (key, side) = ("slot".into(), "enemies".into());
            Participant::with_overrides(key, side, creature(), &starting, &changed(text), true)
        };
        let plain = slot("{}", "{}").unwrap();
        assert_eq!((hp_of(&plain), plain.max_hp), ((Some(17), 3), Some(20)));
        let saved = serde_json::to_value(&plain).unwrap();
        assert!(saved.get("changes").is_none() && saved.get("added_from").is_none());
        let p = slot(
            "{name: Rook the Guard, max_hp: {add: 10}, armor_class: {set: 18}, initiative_bonus: {add: 3}, attack_bonus: {add: 1}, damage_bonus: {add: 1}, speed: {set: 40}, side: rivals, conditions: [Prone, Exhaustion 4], note: Sealed}",
            "{conditions: [Exhaustion (2), Poisoned]}",
        )
        .unwrap();
        let three = started().info(PathBuf::new(), None, true).creatures;
        assert_eq!(three, "Guard", "a number is no name");
        let dir = tempfile::tempdir().unwrap();
        let mut run = Run::new(Uuid::new_v4(), "Arena".into(), vec![p], String::new()).unwrap();
        run.play(Command::Initiative(0, Some(9)));
        run.play(Command::Begin);
        let campaign = stored(&mut run, dir.path());
        for run in [close_and_reopen(&mut run, campaign), run] {
            let p = run.row(0);
            assert_eq!(
                (p.name.as_str(), p.side.as_str()),
                ("Rook the Guard", "rivals")
            );
            let fought = run.info(PathBuf::new(), None, true).creatures;
            assert_eq!(fought, "Guard, Rook the Guard", "the search finds both");
            assert_eq!(p.definition.name, "Guard", "the stat block is as it was");
            assert_eq!(p.definition.fields.stat("max_hp"), Some(20));
            assert_eq!(
                (p.hp(), p.max_hp, p.armor_class),
                (Some(30), Some(30), Some(18))
            );
            assert_eq!((p.initiative_bonus, p.started.hp), (Some(5), Some(30)));
            assert_eq!(p.conditions, ["Exhaustion 4", "Poisoned", "Prone"]);
            let Changes { base, overrides } = p.changes.as_ref().unwrap();
            let rows = overrides.rows(base);
            let row = rows.iter().find(|row| row.label == "Starting conditions");
            assert_eq!(row.unwrap().changed, "Exhaustion 4, Poisoned, Prone");
            let mut pressed = overrides.clone();
            pressed.conditions = vec!["Exhaustion".into()];
            let starts = pressed.starting_conditions(base);
            assert_eq!(starts, ["Exhaustion (2)", "Poisoned"], "it names no level");
            assert_eq!((base.max_hp, base.side.as_str()), (Some(20), "enemies"));
            let bonuses = overrides.table_bonuses(base);
            assert_eq!(bonuses, ["Attack +1", "Damage +1", "Speed 40 ft"]);
        }
        // A linked sheet carries the level separately. The first turn and the saved
        // fight must agree, even when no combat read follows.
        let mut sheet = splat_content_ui::test_support::sheets::sample_sheet();
        sheet.initial.conditions = vec![
            serde_json::json!({"name": "Exhaustion", "id": 4, "level": 3}),
            serde_json::json!({"name": "Prone", "id": 12, "level": 2}),
        ];
        let linked = |change: &str| {
            Participant::with_overrides(
                "member".into(),
                "party".into(),
                sheet.entry().unwrap(),
                &Mapping::new(),
                &changed(change),
                true,
            )
        };
        let member = linked("{}").unwrap();
        assert!(!member.npc);
        let mut run = Run::new(
            Uuid::new_v4(),
            "The ford".into(),
            vec![member],
            String::new(),
        )
        .unwrap();
        run.play(Command::Initiative(0, Some(12)));
        run.play(Command::Begin);
        let campaign = stored(&mut run, dir.path());
        for fight in [close_and_reopen(&mut run, campaign), run] {
            let row = fight.row(0);
            assert_eq!(row.conditions, ["Exhaustion 3", "Prone"]);
            assert_eq!(row.started.conditions, row.conditions);
        }
        // A linked character refuses both overrides. A local slot accepts them.
        let initial = "{conditions: [{name: Exhaustion, level: 3}, Prone]}";
        for (change, expected) in [
            ("{conditions: [Exhaustion]}", "Exhaustion 3"),
            ("{conditions: [Exhaustion 4]}", "Exhaustion 4"),
        ] {
            let why = linked(change).err().unwrap();
            assert!(why.contains("D&D Beyond sets the conditions"), "{why}");
            assert_eq!(
                slot(change, initial).unwrap().conditions,
                [expected, "Prone"]
            );
        }
        let words = "{conditions: [{name: 'Exhaustion (2)', level: 6}]}";
        assert_eq!(slot("{}", words).unwrap().conditions, ["Exhaustion (2)"]);
        // A slot's own starting HP stands while it fits the changed maximum.
        assert_eq!(
            slot("{max_hp: {add: 10}}", "{hp: 12}").unwrap().hp(),
            Some(12)
        );
        let error = slot("{max_hp: {set: 10}}", "{hp: 12}").err().unwrap();
        assert!(error.contains("slot") && error.contains("above"), "{error}");
        assert_eq!(
            slot("{armor_class: {set: 3}}", "{}").unwrap().hp(),
            Some(17)
        );
    }

    #[test]
    fn saved_times_say_their_age_and_when_the_words_change() {
        let now = 10 * 86_400 + 3_600;
        for (age, words) in [
            (0, "just now"),
            (120, "2 min ago"),
            (7_200, "2 h ago"),
            (86_400, "1 day ago"),
        ] {
            assert_eq!(saved_time(now - age, now).0, words);
        }
        for age in (0..4 * 86_400).step_by(131) {
            let (words, until) = saved_time(now - age, now);
            let clock = WordsClock::new(now, until);
            assert_eq!(clock.at(now - 1), now - 1, "a clock set back");
            let Some(until) = until else {
                assert_eq!(words, calendar_date(now - age), "only a date never changes");
                continue;
            };
            assert_eq!((clock.at(until - 1), clock.at(until)), (now, until));
            assert_eq!(saved_time(now - age, until - 1).0, words);
            assert_ne!(saved_time(now - age, until).0, words);
        }
        assert_eq!(calendar_date(1_767_236_400), "2026-01-01");
    }
}
