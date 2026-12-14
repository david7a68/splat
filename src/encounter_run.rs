//! Manual DM controls. These record rulings; they do not execute creature rules.
use crate::state_context::StateContext;
#[path = "encounter_run/ad_hoc.rs"]
pub mod ad_hoc;
#[path = "encounter_run/dock.rs"]
pub mod dock;
pub use splat_campaign::encounter_run::effect;
#[path = "encounter_run/loot.rs"]
pub mod loot;
#[path = "encounter_run/messages.rs"]
pub mod messages;
#[path = "encounter_run/notice.rs"]
pub mod notice;
#[path = "encounter_run/rolling.rs"]
pub mod rolling;
use splat_campaign::encounter_run::undo;
#[path = "encounter_run/start.rs"]
pub mod start;
#[path = "encounter_run/view.rs"]
pub mod view;
use crate::encounter_settings::{Grouping, GroupingWords, Initiative};
#[cfg(test)]
use splat_campaign::encounter_run::Changes;
pub use splat_campaign::encounter_run::{
    AddedFrom, Carry, FightRow, MAX_PARTICIPANTS, NOBODY_PRESENT, Participant, Phase,
};
use splat_campaign::encounter_run::{
    ConcMove, Recovery, SheetShadow, read_saved_bytes, roll_initiative,
};
pub use splat_campaign::encounter_run::{FightSummary, fight_summary, party_at_end};
pub use splat_campaign::encounter_run::{is_player, party_member};

const UNDO_FILE_BYTES: usize = if cfg!(any(test, feature = "test-support")) {
    1024 * 1024
} else {
    undo::SAVED_BYTES
};
const UNDO_MEMORY_BYTES: usize = if cfg!(any(test, feature = "test-support")) {
    32 * 1024 * 1024
} else {
    undo::MEMORY_BYTES
};

/// A `.json` file in the run folder, as one read finds it (#1165): a run of this campaign that
/// reads, ended or not, or a file that does not read. A file that does not read may be a run or
/// may not, so no count of runs and no run's standing holds it.
pub enum RunFile {
    Read(Box<Run>),
    Unread(UnreadRunFile),
}

impl RunFile {
    /// Read the file at `path` as a run of `campaign`, without its Undo steps.
    pub fn read(path: &Path, campaign: Uuid) -> Self {
        let read = read_saved_bytes(path)
            .map_err(|detail| (UnreadCause::Open, detail))
            .and_then(|bytes| {
                Run::from_bytes(path, bytes, campaign)
                    .map_err(|detail| (UnreadCause::NotARun, detail))
            });
        match read {
            Ok((run, _)) => Self::Read(Box::new(run)),
            Err((cause, detail)) => Self::Unread(UnreadRunFile::new(path, cause, &detail)),
        }
    }
}

/// Why a file in the run folder does not read, in the words the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnreadCause {
    /// The system did not give its bytes (no permission, gone, too large).
    Open,
    /// Its bytes are not a run of this campaign that Splat reads.
    NotARun,
}

/// A file in the run folder that does not read (#1165). Its words are made once, at the read:
/// the file's base name and a short sentence; the reader's whole diagnostic is `detail`, for the
/// hover. Whether it holds an unfinished fight is unknown, so it is never a run row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadRunFile {
    pub path: Arc<Path>,
    /// The file's base name, which the list's search finds it by.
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
            UnreadCause::Open => format!("Splat cannot open {name} in the run folder."),
            UnreadCause::NotARun => {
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

/// One read of the run folder: the runs that read, and apart from them the files that do not.
#[derive(Default)]
pub struct RunFolder {
    pub runs: Vec<SavedRunInfo>,
    /// By path.
    pub unread: Vec<UnreadRunFile>,
}

fn read_saved(path: &Path, campaign: Uuid) -> Result<SavedRun, String> {
    splat_campaign::encounter_run::read_saved(path, campaign)
}
pub use ad_hoc::RunCreature;
pub use effect::Condition;
use serde_yaml_ng::{Mapping, Value};
use splat::content::inspiration::Inspiration;
#[cfg(test)]
use splat::content::overrides::{Base, Overrides};
use splat::{content::Entry, execution::dice::Random};
use splat_party::party::calendar_time;
pub use splat_session_records::encounter_run::{
    DeletedRun, RunFolderFault, SETUP_HEADING, SavedRunInfo, Standing, find_run,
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

/// The words after a name in a sheet change's summary. The run header shortens them to `:`.
pub(crate) const SHEET_CHANGED: &str = "’s sheet changed:";

enum Dialog {
    None,
    End,
    Close,
    Stop(crate::combat_sync::StopSync),
}

impl Run {
    fn show_dialog(&mut self, dialog: Dialog) {
        self.page.focus_outcome = matches!(dialog, Dialog::End);
        self.dialog = dialog;
    }

    pub fn ask_end(&mut self) {
        if self.outcome.is_empty()
            && let Some(outcome) = self.outcome_before_continue()
        {
            self.outcome = outcome.to_owned();
        }
        self.show_dialog(Dialog::End);
    }

    pub fn ask_close(&mut self) {
        self.show_dialog(Dialog::Close);
    }
    pub fn dismiss_dialog(&mut self) {
        self.show_dialog(Dialog::None);
    }
    pub fn closing(&self) -> bool {
        matches!(self.dialog, Dialog::Close)
    }
    pub fn ending(&self) -> bool {
        matches!(self.dialog, Dialog::End)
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
/// A campaign's groups, as one run sorts them.
#[derive(Debug, Default)]
pub struct OfferedGroups {
    pub own: Vec<Arc<RunGroup>>,
    pub any: Vec<Arc<RunGroup>>,
    /// Groups for an encounter, when the run cannot say which encounter it is.
    pub other: Vec<Arc<RunGroup>>,
}
/// Arrivals' groups (`keep_arrival_offer`): every offered group in Find a group's list
/// (`kit::Picker`), and the ones that show as rows, in one ordered list with their headings
/// (`items`): this encounter's, tonight's plan's, then the ones the DM chose, each once. The
/// panel draws only the items in view. Made once for each read of the groups or change of the
/// plan, never at a frame: a campaign's groups can be thousands.
#[derive(Default)]
pub struct ArrivalOffer {
    /// What the rows and the list were made from: the groups' read, the run's encounter and the
    /// plan's group IDs.
    made: Option<(
        crate::design::memo::Revision,
        Option<Uuid>,
        crate::design::memo::Revision,
    )>,
    /// The groups for this encounter.
    own: Vec<Uuid>,
    /// The groups for any encounter that tonight's plan names.
    planned: Vec<Uuid>,
    /// The groups the DM chose in Find a group that show for no other reason, newest first.
    picks: Vec<Uuid>,
    /// Every offered group, in the read's order, with its name index: Find a group's list.
    pub choices: Arc<splat_content::matching::choices::ChoiceList<Uuid>>,
    by_id: std::collections::HashMap<Uuid, Arc<RunGroup>>,
    /// The rows in their order, with their headings: the one list the panel draws.
    items: Vec<ArrivalItem>,
    /// Moves on with each change of the list or of the rows: the picker's revision, and the
    /// panel's cue to lay its rows out again.
    pub serial: u64,
    /// The group whose total takes the keyboard, and whose row comes into view, in the next
    /// frame: the one just chosen.
    pub focus: std::cell::Cell<Option<Uuid>>,
    /// A plan row requested before the Groups panel loaded its list.
    pub requested: Option<Uuid>,
    /// The shortest distinguishing folder for equal names.
    details: std::collections::HashMap<Uuid, String>,
}

/// One item of Arrivals' rows: a heading with its count, or a group.
#[derive(Clone)]
pub enum ArrivalItem {
    Heading(&'static str, usize),
    Group(Arc<RunGroup>),
}

impl ArrivalOffer {
    /// Make the rows and the list again when the groups, the encounter or the plan changed.
    /// A chosen group that is no longer offered, or that now shows for another reason, goes
    /// from the chosen ones.
    pub fn keep(
        &mut self,
        groups: Option<&Arc<Vec<Arc<RunGroup>>>>,
        revision: crate::design::memo::Revision,
        source: Option<Uuid>,
        planned: &PlannedGroups,
    ) {
        let inputs = (revision, source, planned.revision());
        if self.made == Some(inputs) {
            return;
        }
        self.made = Some(inputs);
        let offered = groups.map_or_else(OfferedGroups::default, |groups| {
            OfferedGroups::of(groups, source)
        });
        self.planned = offered
            .any
            .iter()
            .filter(|group| planned.contains(&group.id))
            .map(|group| group.id)
            .collect();
        self.own = offered.own.iter().map(|group| group.id).collect();
        let all: Vec<Arc<RunGroup>> = offered
            .own
            .iter()
            .chain(&offered.any)
            .chain(&offered.other)
            .cloned()
            .collect();
        self.choices = Arc::new(splat_content::matching::choices::ChoiceList::new(
            all.iter()
                .map(|group| (group.id, group.name.clone(), Some(group.path.clone()))),
        ));
        self.details.clear();
        let mut counts = std::collections::HashMap::new();
        let mut shared = Vec::new();
        for group in &all {
            if self
                .choices
                .get(&group.id)
                .is_some_and(|row| row.detail.is_some())
            {
                let path = crate::design::layout::picker_folder(&group.path, &group.name)
                    .unwrap_or(&group.path);
                let suffixes: Vec<_> = path
                    .rmatch_indices('/')
                    .map(|(at, _)| &path[at + 1..])
                    .chain(std::iter::once(path))
                    .collect();
                let name = group.name.to_lowercase();
                for &suffix in &suffixes {
                    *counts.entry((name.clone(), suffix)).or_insert(0) += 1;
                }
                shared.push((group, name, suffixes));
            }
        }
        for (group, name, suffixes) in shared {
            let detail = suffixes
                .into_iter()
                .find(|suffix| counts.get(&(name.clone(), *suffix)) == Some(&1))
                .unwrap_or(&group.path);
            self.details.insert(group.id, detail.to_owned());
        }
        self.by_id = all.into_iter().map(|group| (group.id, group)).collect();
        self.order();
    }

    pub fn label(&self, group: &RunGroup) -> String {
        match self.details.get(&group.id) {
            Some(detail) => format!("{} · {detail}", group.name),
            None => group.name.clone(),
        }
    }

    /// The rows again, from the three sets: each group once, under its heading.
    fn order(&mut self) {
        let (own, planned) = (&self.own, &self.planned);
        let by_id = &self.by_id;
        self.picks
            .retain(|id| by_id.contains_key(id) && !own.contains(id) && !planned.contains(id));
        let mut items = Vec::new();
        for (heading, ids) in [
            ("For this encounter", own),
            ("In tonight’s plan", planned),
            ("From group search", &self.picks),
        ] {
            let groups: Vec<&Arc<RunGroup>> = ids.iter().filter_map(|id| by_id.get(id)).collect();
            if groups.is_empty() {
                continue;
            }
            items.push(ArrivalItem::Heading(heading, groups.len()));
            items.extend(groups.into_iter().cloned().map(ArrivalItem::Group));
        }
        self.items = items;
        self.serial += 1;
    }

    /// The rows in their order, with their headings.
    pub fn items(&self) -> &[ArrivalItem] {
        &self.items
    }

    /// The place of group `id`'s row in `items`, if it shows: one look over the rows, made
    /// only for a pick.
    pub fn item_of(&self, id: Uuid) -> Option<usize> {
        self.items
            .iter()
            .position(|item| matches!(item, ArrivalItem::Group(group) if group.id == id))
    }

    /// The groups the DM chose that show for no other reason, newest first.
    pub fn picks(&self) -> impl Iterator<Item = &Arc<RunGroup>> {
        self.picks.iter().filter_map(|id| self.by_id.get(id))
    }

    /// Every offered group.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Whether any group shows as a row.
    pub fn has_rows(&self) -> bool {
        !self.items.is_empty()
    }

    /// The DM chose `id` in Find a group: a group with no row yet comes first among the chosen;
    /// either way its row comes into view with the keyboard in its total.
    pub fn pick(&mut self, id: Uuid) {
        if !self.by_id.contains_key(&id) {
            return;
        }
        if !self.own.contains(&id) && !self.planned.contains(&id) && !self.picks.contains(&id) {
            self.picks.insert(0, id);
            self.order();
        }
        self.focus.set(Some(id));
    }
}

impl OfferedGroups {
    pub fn of(groups: &[Arc<RunGroup>], encounter: Option<Uuid>) -> Self {
        let mut offered = Self::default();
        for group in groups {
            if group.blocked_for(encounter).is_none() {
                match group.encounter {
                    None => offered.any.push(group.clone()),
                    owner if owner == encounter => offered.own.push(group.clone()),
                    Some(_) => offered.other.push(group.clone()),
                }
            }
        }
        offered
    }
}
/// One creature of an encounter group: at full HP, on the group's side unless it says
/// otherwise. A run needs known HP once combat begins, so a creature with none is refused.
fn group_member(
    key: String,
    group: &RunGroup,
    member: &GroupMember,
    instance: &str,
) -> Result<Participant, String> {
    member
        .overrides
        .resolve_for(&member.entry, &group.side)
        .map_err(|error| format!("{} ({}): {error}", group.name, member.entry.name))?;
    let mut participant = Participant::with_overrides(
        key,
        group.side.clone(),
        (*member.entry).clone(),
        &Mapping::new(),
        &member.overrides,
        true,
    )?;
    // The one member-fault form (Contract B, R): `<shown> (as <base>): <cause>.`
    let max = participant.max_hp.ok_or_else(|| {
        crate::encounters::member_fault(
            member
                .overrides
                .name
                .as_deref()
                .unwrap_or(&member.entry.name),
            Some(&member.entry.name),
            None,
            crate::encounters::NO_MAX_HP_CAUSE,
        )
    })?;
    // A creature joins at full HP. A party member joins with the HP of their note, which the
    // session's carry may then change (`Command::MemberJoins`).
    if !is_player(&participant) || participant.hp().is_none() {
        participant.set_hp(Some(max));
        if let Some(started) = &mut participant.started {
            started.hp = Some(max);
        }
    }
    participant.initiative_group = Some(instance.to_owned());
    participant.added_from = Some(AddedFrom {
        group: group.name.clone(),
        instance: instance.to_owned(),
        round: 0,
        group_id: Some(group.id),
    });
    Ok(participant)
}
type State = splat_campaign::encounter_run::State;
/// What an arrival is called, as its parts: its group (or the creatures added by hand), and,
/// when another group has its name, the first member that tells them apart.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrivalName {
    group: String,
    member: Option<String>,
}

impl ArrivalName {
    /// The whole name: `Rival Team (Rival Captain 2)`, or the group alone.
    fn whole(&self) -> String {
        match &self.member {
            Some(member) => format!("{} ({member})", self.group),
            None => self.group.clone(),
        }
    }
}

/// The state, groups and scale an answer in Arrivals was worked out from: the count of steps
/// kept or taken back, and the revisions of the two reads (never an address, which a freed read
/// can hand to the next one).
type ArrivalKey = (
    u64,
    crate::design::memo::Revision,
    crate::design::memo::Revision,
);
/// What an Arrivals line says comes from the run's steps, the groups' read and the scale's read
/// (ruling M6: the owner's revisions, never a hash of the line's parts).
type ArrivalLineKey = (
    crate::design::memo::Revision,
    crate::design::memo::Revision,
    crate::design::memo::Revision,
);
/// What each group would make the fight, with the XP its members on the other side add.
/// Per group: the fight it makes (with its word: groups without one are not listed) and the
/// XP it adds.
pub(crate) type ArrivalWords = BTreeMap<Uuid, (crate::difficulty::Difficulty, u64)>;
/// Each carried player's place in the roster, and HP and temporary HP from their sheet.
type SheetValues = Vec<(usize, Option<i64>, i64)>;
/// A fresh Setup can follow a change of session only while the player
/// still has the values that Splat assigned. A saved Setup owns its HP.
struct SetupHp {
    index: usize,
    sheet: (Option<i64>, i64),
    assigned: (Option<i64>, i64, Option<i64>),
}

impl SetupHp {
    fn values(p: &Participant) -> (Option<i64>, i64, Option<i64>) {
        (p.hp(), p.temporary_hp, p.max_hp)
    }
}
/// HP that came from the last fight, not from the sheets.
pub struct CarriedHp {
    saved: bool,
    from: String,
    sheets: SheetValues,
    /// Fights whose runs could not be read, so their HP is not here.
    missing: Vec<String>,
    /// Where `Use the saved HP` for this rest sits in the Undo steps: the history's length
    /// just after it. A rest makes a new `CarriedHp`, so an older rest's use is never this one's.
    used_at: Option<usize>,
}
/// A run step as the owner of its footer result: this run, and the step's number in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOwner {
    run: Uuid,
    step: u64,
}

crate::design::results::result_scope!(StepOwner, run: Uuid);

/// The footer result of one step (the saved HP's use and its Undo, a recharge roll, an
/// arrival). Its words are worked out from the run's state while it is the newest step's.
pub struct StepResult {
    owner: StepOwner,
}

impl crate::design::results::Kept for StepResult {
    type Owner = StepOwner;
    // The step leaves the Undo stack: undone, dropped as the oldest, or taken out.
    // A changed run file keeps the steps (the run chooses Save as new or Replace).
    // Its Undo is the step's Undo.
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> StepOwner {
        self.owner.clone()
    }
}

// How many timeline facts (`Run::timeline_fact`, which copies the run's name) this thread made,
// for a test that an unchanged poll copies none.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub(crate) static TIMELINE_FACTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Fight {
    initiative: Initiative,
    storage: Option<Storage>,
    disk_conflict: bool,
    dirty: bool,
    state: State,
    /// The Undo steps, oldest first, each whole (`UndoStep`). A step joins or leaves only by
    /// `push_step`, `take_back` (with the step its push dropped), a sheet's update and the open.
    history: Vec<UndoStep>,
    /// The next step's number.
    next_step: u64,
    /// The steps Undo took back, for Redo (`Redo`, `Run::travel`). Never saved.
    redo: Redo,
    /// The footer results of the steps, one per step, each owned by its step of this run. Ends:
    /// the step's Undo or its drop from the Undo stack (`owner_changed`), the run's close (the
    /// run goes). Only the newest step's result shows.
    step_results: crate::design::Results<StepOwner, StepResult>,
    /// The scope of `step_results`: made when this run opens, and kept when its saved file
    /// gets a new id (Save as a new run), so its results stay with the run on screen.
    results_scope: Uuid,
    /// How many of the oldest steps came from the run file. Undo of an ending among them makes
    /// the fight live again by `continue_blocked`, as Continue fight does. Never saved.
    saved_steps: usize,
    /// How many steps the DM has taken or taken back since this opened. A sheet's change is
    /// not one, and neither is opening a run to read it. Never saved.
    dm_steps: usize,
    /// Counts every kept step and every Undo, so a result can name the step it belongs to.
    /// Its revision keys Arrivals' kept lines (`arrival_lines`). Never saved.
    revision: crate::design::memo::Revised<u64>,
    syncs: BTreeMap<usize, crate::combat_sync::CombatSync>,
    sync_shadows: BTreeMap<usize, SheetShadow>,
    /// A value reached the run with no step of its own, so Undo stops there.
    undo_stopped: bool,
    undo_boundary: Option<String>,
    /// The participant whose initiative the last step set, to merge keystrokes.
    last_initiative: Option<usize>,
    /// The step that joined a planned group from the DM screen's encounter tile, with the
    /// group's name: its footer result shows in that tile while the step is the newest
    /// (`plan_join_result`). Ends with its step: an Undo, a later step, the run's close.
    /// Never saved.
    plan_join: Option<PlanJoin>,
    /// Why a run opened from a save has no Undo steps from before, when its file gave none.
    no_saved_undo: Option<&'static str>,
    /// The file's Undo steps could not be read. The run says so until the DM dismisses it.
    undo_unread: bool,
    /// The Undo steps that were arrivals, by step: a step that leaves the stack leaves here
    /// (`end_step_result`). Arrivals' footer reads the newest step's (`arrival_now`).
    arrival_steps: BTreeMap<u64, Arrival>,
    /// The Undo steps that added a planned group, by step: they changed another file too, so
    /// their Undo leaves nothing to redo. What the step is, apart from its ticket
    /// (`plan_join`), which a later save ends; a step that leaves the stack leaves here
    /// (`end_step_result`).
    plan_steps: BTreeSet<u64>,
}

impl Fight {
    fn prepare(mut participants: Vec<Participant>) -> Result<State, String> {
        if participants.is_empty() {
            return Err("Add at least one participant before running the encounter.".into());
        }
        let mut counts = BTreeMap::new();
        for p in &participants {
            *counts.entry(p.name.clone()).or_insert(0) += 1;
        }
        // A name that is already unique stays. A number never lands on one, because a field's
        // id comes from a name, and an override can name a creature `Goblin 2`.
        let mut used: std::collections::BTreeSet<String> = counts
            .iter()
            .filter(|(_, count)| **count == 1)
            .map(|(name, _)| name.clone())
            .collect();
        let mut seen = BTreeMap::new();
        for p in &mut participants {
            if counts[&p.name] > 1 {
                let count = seen.entry(p.name.clone()).or_insert(0);
                let mut name;
                loop {
                    *count += 1;
                    name = format!("{} {}", p.name, count);
                    if !used.contains(&name) {
                        break;
                    }
                }
                used.insert(name.clone());
                p.name = name;
            }
        }
        let (seed, _) = crate::hermetic::new_uuid().as_u64_pair();
        let seed = seed.swap_bytes();
        let mut state = State {
            sides: Default::default(),
            order: (0..participants.len()).collect(),
            participants,
            cursor: 0,
            round: 0,
            phase: Phase::Setup,
            log: vec!["Fight prepared from the saved encounter.".into()],
            last_change: None,
            loot: BTreeMap::new(),
            roll_results: BTreeMap::new(),
            random: Random::seeded(seed),
        };
        state.keep_sides();
        Ok(state)
    }

    fn new(state: State) -> Self {
        Self {
            initiative: Initiative::default(),
            storage: None,
            disk_conflict: false,
            dirty: true,
            state,
            history: Vec::new(),
            redo: Redo::None,
            next_step: 0,
            step_results: crate::design::Results::new(),
            results_scope: Uuid::new_v4(),
            saved_steps: 0,
            dm_steps: 0,
            revision: crate::design::memo::Revised::new(0),
            syncs: BTreeMap::new(),
            sync_shadows: BTreeMap::new(),
            undo_stopped: false,
            undo_boundary: None,
            last_initiative: None,
            plan_join: None,
            no_saved_undo: None,
            undo_unread: false,
            arrival_steps: BTreeMap::new(),
            plan_steps: BTreeSet::new(),
        }
    }
}

pub struct RunPage {
    /// The row the keyboard reached with Ctrl+Up or Ctrl+Down, without selecting it: Space,
    /// H, Enter and the row menu act on it (`Run::key_row`). By the participant's key, so a
    /// row that goes (Undo of an arrival) takes it away. Any selection ends it.
    keyboard_row: Option<String>,
    /// The next frame puts the keyboard on the Conditions tab's first control (`C`).
    pub focus_conditions: bool,
    /// The next frame puts the keyboard on Begin combat (Enter after the last initiative).
    pub focus_begin: bool,
    pub selected: usize,
    /// More targets for one amount, beside the selected row. Never saved.
    pub also: BTreeSet<usize>,
    /// The targets that take half of a damage amount, for a save.
    pub halved: BTreeSet<usize>,
    pub panel: Panel,
    pub focus_amount: bool,
    /// The row whose effect the dock's field is open for, by key.
    pub effect_open: Option<String>,
    /// The Conditions tab's `Other effect…` field takes focus on its next frame.
    pub focus_other_effect: bool,
    /// Correct's `Heal` field takes focus on its next frame.
    pub focus_heal: bool,
    /// Correct's `Tag` field takes focus on its next frame.
    pub focus_tag: bool,
    pub focus_note: bool,
    pub scroll_to_selected: bool,
    /// The open roster editor. Correct keeps a separate draft.
    live_initiative: Option<view::InlineInitiative>,
    /// Lookup is beside the run, so the run's own panel gives up its space.
    pub hide_panel: bool,
    /// The Log and Prep have a column independent of the selected participant's card.
    pub reading_column: bool,
    /// An act that makes this ended fight live again waits for the app, which has the Timeline.
    pub wants_unend: Option<Unend>,
    /// Lookup is open. Letters are then the next word of a search, never a command.
    pub lookup_open: bool,
    /// A link the DM followed in the side panel.
    pub lookup_request: Option<usize>,
    pub sheet_page: usize,
    pub focus_field: Option<usize>,
    pub focus_first_missing: bool,
    /// The panel needs its space back, so Lookup should close.
    pub close_lookup: bool,
    pub wants_sign_in: bool,
    pub wants_packages: bool,
    pub wants_new_group: bool,
    pub wants_group_editor: Option<String>,
    /// A button took the keyboard from the panel beside the run, so it goes back.
    pub return_focus: bool,
    /// Whether the panel beside the run is Notes, where words typed in Amount belong.
    pub notes_open: bool,
    /// The end step just opened, and its one field takes the keyboard.
    pub focus_outcome: bool,
}

pub struct Run {
    fight: Fight,
    pub page: RunPage,
    pub name: String,
    pub id: Uuid,
    /// The encounter this run came from. Saves from before this was kept have none.
    pub source: Option<Uuid>,
    /// Recheck only this encounter when its file metadata changes. Never rebuild the catalogue per frame.
    /// The campaign root and the file's path in it, which the setup file line shows as the
    /// editor does (`Encounters/Shrine of Cinders.md`, FA11).
    pub roster_source: Option<(PathBuf, String)>,
    roster_stamp: Option<(Option<std::time::SystemTime>, u64)>,
    pub roster_faults: Vec<crate::encounters::RosterFault>,
    /// The roster slot of each unread row, by its participant key, with the row's line, so a
    /// setup row marks its own fault (FF1). It changes with `roster_faults` and nowhere else.
    roster_fault_keys: BTreeMap<String, usize>,
    pub roster_names: BTreeMap<String, String>,
    roster_names_revision: Option<Uuid>,
    /// What a player character's inspiration does, from the campaign's rules. None when its
    /// packages define no inspiration rule.
    pub inspiration: Option<Inspiration>,
    dock: rolling::Dock,
    // The page remembers an applied cast only while its step can be undone or redone.
    casts: BTreeMap<u64, rolling::Cast>,
    /// Participants, by key, whose inspiration the run spent and whose sheet does not show it
    /// yet. Saved with the run.
    spent_inspiration: BTreeSet<String>,
    /// What the last read of each row's sheet says about their inspiration.
    sheet_inspiration: BTreeMap<usize, bool>,
    pub recovery: Recovery,
    /// Save as a new run changes the id. Carry the open fields to that copy
    /// at the next checkpoint, leaving no drafts on the previous run.
    draft_owner: Uuid,
    /// Each character's cached portrait, by D&D Beyond ID.
    portraits: BTreeMap<String, Option<PathBuf>>,
    portraits_read: Option<Instant>,
    /// What each group in Arrivals would make the fight, with the XP its members on the other
    /// side add, worked out for one `revision`, one read of the groups and one scale. Never saved.
    arrival_words: Option<(ArrivalKey, ArrivalWords)>,
    /// Arrivals' difficulty lines, fitted and kept by group (point 1 of the round 29 review):
    /// this run's own, so they die with it and no other run reads them.
    arrival_lines: crate::difficulty::Kept<Uuid, Option<crate::difficulty::Fitted>, ArrivalLineKey>,
    /// The groups' revision that `arrival_lines` was last trimmed to.
    arrival_lines_seen: Option<crate::design::memo::Revision>,
    /// Arrivals' rows and its Find a group list (`keep_arrival_offer`).
    pub arrival_offer: ArrivalOffer,
    /// How often frames asked for the Arrivals words, and how often they were worked out.
    #[cfg(any(test, feature = "test-support"))]
    arrival_counts: (usize, usize),
    /// The Encounters page's snapshot that `groups` and `scale` came from (`set_reads`).
    reads_from: Option<Uuid>,
    /// A new revision with each new read of `groups` (a reload replaces it, also while
    /// Arrivals is closed). The Arrivals caches are keyed by it.
    groups_read: crate::design::memo::Revised<()>,
    /// A new revision with each new read of `scale`.
    scale_read: crate::design::memo::Revised<()>,
    /// The tie's Move words (`move_choice`) for the arrival's and the passed row's names, made
    /// once for them: an unchanged frame builds no form. Replaced when another tie shows.
    /// Never saved.
    tie_choice: Option<(String, String, crate::design::outcome::ChoiceWords)>,
    /// Never saved.
    pub carried: Option<CarriedHp>,
    automatic_hp: Vec<SetupHp>,
    pub rest_order: u64,
    /// The last standalone roll. A participant's result follows that card.
    standalone: Option<dock::StandaloneRoll>,
    /// A recharge roll's result: its die in the dock's total place and its words in the
    /// footer, while its act is the DM's newest (`recharge_result`, X4).
    recharged: Option<Recharged>,
    /// Correct's DM note typed and not added yet, by the key of the row it is for. Only
    /// adding that note (`Command::Note`) ends its words; another row's step, a selection
    /// or a roll keeps them.
    pub note_fields: BTreeMap<String, String>,
    pub dice: String,
    pub dice_error: Option<String>,
    pub outcome: String,
    pub error: Option<String>,
    pub setup_details: String,
    dialog: Dialog,
    /// Words typed in the dock's effect field, by the key of the row they are for. They wait
    /// for that row when the field closes without Enter.
    pub effect_fields: BTreeMap<String, dock::EffectField>,
    /// Setup's `Heal` amounts in Correct, by the key of the row they are for (`heal_in_setup`).
    /// A heal that runs, or Escape in its field, ends its row's words.
    pub heal_fields: BTreeMap<String, String>,
    /// Correct's `Tag` words typed and not set yet, by the key of the row they are for
    /// (`set_tag`). Setting the tag, or Escape in its field, ends its row's words.
    pub tag_fields: BTreeMap<String, String>,
    /// Sync starts by itself for each linked player, and again after a connection comes back.
    pub keep_party_synced: bool,
    pub connected: bool,
    /// Test builds have no session. This lets the party-sync control be exercised.
    pub simulate_connection: bool,
    /// What sync changed. The next run action or sync event clears it.
    pub notice: Option<String>,
    notice_changes: usize,
    /// How many Undo steps the last sheet update removed: set by `reconcile_sync_history`,
    /// taken by `note_sync_changes` for its notice (FJ1).
    removed_steps: usize,
    pub notice_summary: Option<String>,
    inline_totals: BTreeMap<String, String>,
    correct_totals: BTreeMap<String, String>,
    pub setup_inputs: BTreeMap<usize, String>,
    /// The recording needs a look, shown where the run's notices go, so nothing moves.
    pub recording_notice: Option<&'static str>,
    pub copy_label: Option<String>,
    /// The account's one status function supplies the offline colour too.
    pub account_status: Option<crate::design::Status<'static>>,
    /// Why this ended fight cannot go on, when it is not the fight that was played last. The
    /// app works it out when the Timeline or the run changes, for the view to show. The acts
    /// work it out again (`unend`). Never saved.
    pub continue_blocked: Option<&'static str>,
    /// The answer to the DM's last refused Continue fight or Undo of the ending (issue #507),
    /// with the reason it answered and whether the fight's encounter existed then (its words
    /// say so). It belongs to that attempt: Dismiss, the next attempt, the app's next working-out
    /// with another reason, and the encounter deleted or restored (`answer_still_stands`) end
    /// it. Never saved.
    pub unend_refused: Option<(&'static str, bool, crate::design::results::Refusal)>,
    /// The answer to the DM's last refused Undo of a run step: the run
    /// file changed on disk, or could not be written, so nothing was undone. It belongs to that
    /// attempt: Dismiss, the next Undo, the next step and the DM's choice of how to keep the
    /// run (`keep_this_run`, `save_as_new_run`) end it. Never saved.
    pub undo_refused: Option<crate::design::results::Refusal>,
    /// Opened from a save.
    reopened: bool,
    /// Why Prep's `Edit encounter` did not open this run's encounter. This run owns it: the
    /// next press of `Edit encounter` ends it, and it ends with the run (closing it, another
    /// run, a campaign change). A draft refusal also ends when no draft blocks any more (the
    /// app checks it while one is stored).
    pub prep_refusal: Option<PrepRefusal>,
    pub content: Option<Arc<crate::lookup::ContentIndex>>,
    /// The Party page's sheet for the selected participant, when there is one.
    pub sheet: Option<Arc<splat::character::EntitySnapshot>>,
    pub sheet_for: Option<usize>,
    /// Words typed in Amount beside Notes. A letter is never the one number.
    pub for_note: Option<String>,
    /// The most recent failed recovery copy, while the original is still unsaved.
    pub copy_failure: Option<String>,
    /// The campaign's encounter groups, as they read from disk, once they have been read
    /// (`set_reads`). A run does not save these.
    pub groups: Option<Arc<Vec<Arc<RunGroup>>>>,
    /// The campaign's XP budget table and party, once they have been read (`set_reads`).
    pub scale: Option<Arc<crate::difficulty::Scale>>,
    /// The campaign's creatures that can join a fight, once they have been read.
    creatures: ad_hoc::CreatureSearch,
    /// The groups linked in tonight’s plan. These come first in the panel.
    pub planned: PlannedGroups,
    pub ad_hoc: ad_hoc::AdHoc,
    /// The total typed beside each group in the panel, until it is used.
    pub group_totals: BTreeMap<Uuid, String>,
    /// The campaign's party members (`members::source`), once they have been read. Arrivals
    /// offers each one who is not present in the fight (`members_to_join`).
    pub party: Option<Arc<Vec<Arc<RunCreature>>>>,
    /// The total typed beside each party member in Arrivals, by the member's id, until used.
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
/// How an added group's log line starts. The group panel shows that line while it is the last.
const GROUP_ADDED: &str = "Encounter group ";
/// How one creature's log line starts, with no group to name.
const ONE_ADDED: &str = "Added by hand: ";
/// How the log line of a party member who joins late starts.
const MEMBER_JOINED: &str = "Joins the fight: ";
/// How a step on several rows names them, after its count: `8 damage to 3 participants`. A
/// tight Undo gives these words up, and the half count after them, before it says `Undo` alone.
const SEVERAL_TARGETS: &str = " participants";
/// How a several-row damage step counts the rows that took half.
const HALF_FOR: &str = ", half for ";
/// The source at the start of an Undo step that a sheet made. A tight Undo gives it up before
/// its target.
const SHEET_SOURCE: &str = "D&D Beyond ";
/// What a saved run may hold. A larger one does not open again.
const DISK_CONFLICT: &str =
    "The fight file changed on disk. Splat stopped saving. Choose how to keep this fight.";
pub const MAX_FROM_SHEET: &str =
    "Maximum HP comes from the D&D Beyond sheet while sync is on. Stop sync to change it here.";
/// What `Last:` says after a long rest fills a saved Setup's HP. It is no Undo step.
/// After the names a fight's rule refused: where the DM gives the values.
const SET_HP_FIRST: &str = "Set current and maximum HP in Correct first.";
const REST_STEP: &str = "full HP after long rest";
/// The log's words for full HP after a restoring rest, wherever the run learns of it.
const REST_LOG: &str = "Party HP is full after the long rest.";
/// The Undo step that puts back the HP a Setup had before the rest.
pub(crate) const SAVED_HP_STEP: &str = "use saved HP";
const SESSION_HP_STEP: &str = "change starting HP";
/// Where a long rest's saved-HP offer stands on a saved Setup (`Run::saved_hp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedHp {
    /// No offer: no saved Setup, no hero, or a hero's HP changed after the rest.
    None,
    /// The rest's full HP stands, so `Use the saved HP` can put back the Setup's HP.
    Offered,
    /// `Use the saved HP` is the newest step: its result and Undo apply.
    Used,
}
/// Why Continue fight is not offered: a fight or a rest has a later place in the order of play.
/// R23 (Q-n, AJ3, SJ4): the result first, then its cause.
pub const CONTINUE_LATER: &str = "This fight cannot go on: a later fight or rest was played. Start another fight to play it again.";
/// Why Continue fight is not offered: the Timeline has no event for this fight.
const CONTINUE_NO_EVENT: &str =
    "This fight cannot go on: it is not on the Timeline. Start another fight to play it again.";
/// The cause alone, for a fight whose encounter is deleted: no new run can start from it.
const CONTINUE_LATER_GONE: &str = "This fight cannot go on: a later fight or rest was played.";
const CONTINUE_NO_EVENT_GONE: &str = "This fight cannot go on: it is not on the Timeline.";
/// The words for a `continue_blocked` reason. A reason's next step, `Start another fight …`, is
/// true only while the fight's encounter exists; for a deleted encounter only the cause stays.
pub(crate) fn continue_reason(reason: &'static str, encounter_exists: bool) -> &'static str {
    match reason {
        CONTINUE_LATER if !encounter_exists => CONTINUE_LATER_GONE,
        CONTINUE_NO_EVENT if !encounter_exists => CONTINUE_NO_EVENT_GONE,
        _ => reason,
    }
}
/// Why Continue fight is not offered: the Timeline cannot say which fight was played last.
const CONTINUE_NEEDS_TIMELINE: &str =
    "Splat cannot read Timeline.md. Fix it on the Timeline page to continue this fight.";
/// Why the act refused: `Timeline.md` changed on disk under an edit that is not saved yet, so
/// Splat cannot be sure which fight was played last. It is never a run error, so it goes when
/// the Timeline's next change works the rule out again.
const CONTINUE_DISK_CHANGED: &str =
    "Timeline.md changed on disk. Settle it on the Timeline page to continue this fight.";

/// Each unread roster row's slot key, the key its participant has, with the row's line. The key
/// is the row's own (`slot=` in its note) or its file line's, as `list_formats` gives a slot.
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
                    // `list_formats` reads the whole file, so its slot names the file's line.
                    .unwrap_or_else(|| format!("actor_line_{line}"));
                (key, line)
            })
        })
        .collect()
}

/// Why Continue fight is not offered for this ended fight, if it is not.
///
/// Continue fight is for a fight that ended by mistake, and that fight is the one that was
/// played last. For that fight, neither Continue fight nor its Undo changes which fight was
/// played last, so the next fight still starts each player from the right HP, and the
/// Timeline needs no order to restore. For any other ended fight the DM starts a new run.
///
/// The order is the one carried HP follows: each event's place, and the story's order where
/// places are equal. Only fights and long rests have a place in it. A long rest counts whatever
/// it restored, because the DM can still change that ruling.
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
/// An act that makes an ended fight live again. Both go by `continue_blocked`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unend {
    Continue,
    /// Undo of an ending that came from the run file.
    Undo,
}
/// The Undo step an ending makes. While it is the newest step, Undo is how the fight goes on.
/// An Undo step's label, and the words in it that name what it acted on (`describe_named`).
type Named = (String, Option<String>);
const END_STEP: &str = "end encounter";
const NEXT_STEP: &str = "next turn";

/// Stored steps keep their identifiers when the name of a control changes.
fn step_name(label: &str) -> &str {
    if label == END_STEP {
        "end fight"
    } else {
        label
    }
}
/// The Undo step that takes an ending away.
const CONTINUE_STEP: &str = "continue fight";
/// The reason for an empty Undo in a run whose file is from before Splat kept Undo steps.
const UNDO_NOT_KEPT: &str = "Nothing to undo since reopening";
/// The reason for an empty Undo after the file's steps could not be read.
const UNDO_UNREAD_REASON: &str = "Nothing to undo. Splat could not read the saved Undo steps.";
/// What the run and its log say, once, when the file's Undo steps could not be read.
pub(crate) const UNDO_UNREAD: &str = "Splat could not read this run’s saved Undo steps, so Undo starts again from here. No turn, HP or condition was lost.";
/// The result of `Use the saved HP`, until the next step.
pub const SAVED_HP_USED: &str = "Party HP set to the saved values.";
pub const CLOSE_BLOCKED: &str =
    "Wait for pending sync changes, resolve conflicts, or stop party sync before closing.";
/// What the one party action does when pressed.
pub enum PartySync {
    Start(Vec<usize>),
    Stop(Vec<usize>),
}
/// What the run strip shows on other pages.
pub struct Strip {
    pub round: u64,
    pub current: Option<String>,
    pub next: Option<String>,
    pub conflict: Option<String>,
    /// A sync stopped when the session ended.
    pub sync_stopped: bool,
    /// Whose changes a stopped sync has not sent.
    pub unsent: Vec<String>,
    /// A sync reports an error.
    pub sync_error: Option<String>,
    /// The last save failed, so the run is only in memory.
    pub not_saved: bool,
    pub running: bool,
    pub name: String,
}
#[derive(Clone)]
pub enum Command {
    RollNpcs(Grouping),
    Npc(usize, bool),
    RollMode(usize, i8),
    /// The creature group of this row takes its initiative by a roll or by its score.
    InitiativeBy(usize, start::InitiativeBy),
    /// The creature group of this row takes its HP as the average or rolled from its dice.
    HpBy(usize, start::HpBy),
    /// A short tag on the row, such as a miniature's colour; empty words take it away.
    Tag(usize, String),
    Begin,
    Next,
    Move(usize, usize),
    MoveArrivalBefore(usize, usize),
    End(String),
    /// Take the ending away, so that play goes on from the turn the fight ended on.
    Continue,
    Health(usize, Option<i64>, Option<i64>),
    TempHp(usize, i64),
    Damage(usize, i64),
    Heal(usize, i64),
    Initiative(usize, Option<i64>),
    RollInitiative(usize),
    Bonus(usize, Option<i64>),
    Presence(usize, bool),
    /// Words the DM typed for a condition or an effect, read with their time.
    Condition(usize, String),
    RemoveCondition(usize, usize),
    /// Spend one use of the effect at this place; with none left it is refused.
    Spend(usize, usize),
    /// Mark the recharge effect at this place spent, or roll to make it ready again.
    Recharge(usize, usize),
    /// Give every use of the effect at this place back, or make its recharge ready.
    Refill(usize, usize),
    Concentration(usize, bool),
    /// The participant concentrates on this spell (`Run::concentrate_on`): a spell it
    /// concentrated on before ends, with the saves owed for it.
    Concentrate(usize, String),
    DeathSaves(usize, u8, u8),
    Note(usize, String),
    /// Add every member of an encounter group, on this total, or by rolling.
    AddGroup(Arc<RunGroup>, Option<i64>),
    /// One line of creatures with no group behind them.
    AddCreature(Arc<RunGroup>, Option<i64>),
    /// A party member who was not in the fight joins it (`member_joins`): a group of one, on
    /// this total or by rolling, with the HP the session carries (`Participant::carry_over`).
    MemberJoins(Arc<RunGroup>, Option<i64>, Option<Carry>),
    /// One amount on several targets, as one step of undo.
    Several(Vec<Command>),
    /// HP and temporary HP put back as the sheets or the saved setup hold them, as one step.
    FromSheets(Vec<Command>),
    /// Record a row's pending concentration save: made, or failed (concentration ends).
    ConcSave(usize, bool),
    /// A roll on a marked table in a note, on this run's dice, with its row in the log.
    TableRoll(TableStep),
    /// Rolls for loot on campaign tables, for the encounter or its creatures, as one step. It
    /// still works once the fight has ended, because that is when the party searches.
    Loot(Vec<loot::LootRoll>),
}

/// Only Run::roll_table can prepare the Log line with the dice stream that produced it.
#[derive(Clone)]
pub struct TableStep {
    dice: String,
    random: Random,
    line: String,
}

impl Command {
    fn starts_turn(&self) -> bool {
        matches!(self, Self::Begin | Self::Next | Self::Continue)
    }
}

/// A recharge roll's result (X4): its die in the dock's total place, with its accessible
/// name, and the footer's words, which are also the total's hover. It belongs to the DM's
/// act that rolled it, by `dm_steps`: any later act of the DM (a step, a roll, an Undo) ends
/// it, in one rule (review of PR 292).
#[derive(Clone)]
pub struct Recharged {
    die: i64,
    name: String,
    words: String,
    step: usize,
}

/// A step that Undo took back, kept for its Redo: the run's state as Undo found it (the
/// step's result with its dice, and any roll after it), the step's name and its original id.
#[derive(Clone)]
pub struct Undone {
    after: State,
    label: String,
    target: Option<String>,
    from_sheet: bool,
    id: u64,
    /// The run file as it held the step, which Redo puts back (`Run::moved_file`).
    file: Before,
}

/// The run file's bytes for a move (#1089), decided where they came from, when the step is
/// kept, and never judged later: `Exact` only when the file held the run whole at that moment
/// (no change waited to be saved). Whatever later makes them wrong marks them `Rebuilt` at
/// once, by the one function `Before::rebuild`.
#[derive(Clone)]
pub enum Before {
    /// The file's own bytes: a move writes them back as they are.
    Exact(FileBytes),
    /// A move writes the run as Splat serializes it, for this reason.
    Rebuilt(Rebuilt),
}

/// Why a move writes the run serialized and not the file's own bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rebuilt {
    /// The run had no file, or changes not on disk, when the step was kept.
    NotOnDisk,
    /// The step was read from the run file: the bytes before it were never read.
    Reopened,
    /// A change that is not a step came after it: a roll, a setting, a Prep, a sheet's update.
    Changed,
    /// The kept bytes went past the memory cap, or the limit dropped a step the file held.
    Memory,
}

impl Before {
    /// The one way bytes stop being exact.
    fn rebuild(&mut self, why: Rebuilt) {
        if let Self::Exact(_) = self {
            *self = Self::Rebuilt(why);
        }
    }
    fn exact(&self) -> Option<&FileBytes> {
        match self {
            Self::Exact(bytes) => Some(bytes),
            Self::Rebuilt(_) => None,
        }
    }
}

/// One Undo step, whole: the run before it and every part that goes with it. The run keeps one
/// list of these, so no part of a step can fall out of line with another: a step has a name,
/// a number and its file's bytes, or it is not a step.
///
/// A step's parts are one value, and there is no list of names beside the steps to push to
/// on its own:
///
/// ```
/// fn newest(run: &splat_encounters_ui::encounter_run::Run) -> Option<&str> {
///     run.last_step()
/// }
/// ```
///
/// ```compile_fail
/// fn name_alone(run: &mut splat_encounters_ui::encounter_run::Run) {
///     run.history_labels.push(String::new());
/// }
/// ```
#[derive(Clone)]
struct UndoStep {
    /// The run as it was before the step.
    before: State,
    /// What the step did, for a named Undo.
    label: String,
    /// True when a sheet made the step, not the DM. Only such a step may give up its source
    /// when Undo is tight.
    from_sheet: bool,
    /// The words in the label that name what the step acted on, the row's name or a loot
    /// table, as `describe` made them. Undo shortens them from these parts, and never reads
    /// them back out of the label (a row named `2` is not the `2` of `DC 12`).
    target: Option<String>,
    /// The step's number in this run, the owner of the footer result it gives (the saved HP's
    /// use, a recharge roll, an arrival). Not saved: a reopened run numbers its steps again
    /// when it opens.
    id: u64,
    /// The run file's bytes from before the step and the step it pushed out at the limit.
    /// Never saved.
    file: StepFile,
}

impl UndoStep {
    /// The step as the run file writes it (`undo::save`).
    fn kept(&self) -> undo::Kept<'_> {
        undo::Kept {
            before: &self.before,
            label: &self.label,
            from_sheet: self.from_sheet,
        }
    }
}

/// What a history step keeps beside its state: the file's bytes from before it, and the
/// oldest step that its push dropped at the limit, which its Undo puts back, so the run after
/// the Undo is the run the bytes hold.
#[derive(Clone)]
struct StepFile {
    before: Before,
    displaced: Option<Box<Displaced>>,
}

/// A step that a push dropped at the limit, whole: its own `StepFile` without a second
/// displaced step (its bytes are then `Rebuilt::Memory`).
#[derive(Clone)]
struct Displaced {
    step: UndoStep,
    arrival: Option<Arrival>,
    plan: bool,
    saved: bool,
}

/// What Redo can put back. It is one state machine with the Undo steps, and one function
/// moves both (`Run::travelled`): an Undo of a step makes it `Ready` with that step on top, a
/// Redo takes the top step off. `at` is the run as the last move left it (its step count and
/// its Log's length): a step, a roll or any new Log line since ends it. A new step
/// (`keep_step`), a sheet's change of the steps, and an Undo that also touched another file
/// (an ending, a planned group's add) make it `None`. Never saved: Redo lasts the session.
#[derive(Clone, Default)]
pub enum Redo {
    #[default]
    None,
    Ready {
        steps: Vec<Undone>,
        at: (u64, usize),
    },
}

/// A move through the run's steps (`Run::travel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Travel {
    Undo,
    Redo,
}

/// The number in a name that is this base name, counting a plain name as the first.
fn number_in_name(name: &str, base: &str) -> Option<u64> {
    if name == base {
        return Some(1);
    }
    // A number this large is part of the name. Nothing can count on from it.
    name.strip_prefix(base)?
        .strip_prefix(' ')?
        .parse()
        .ok()
        .filter(|number: &u64| *number < 1 << 53)
}
/// New participants with their run keys: each `(one, count)` (a roster row at Start fight, a
/// group's member as it joins) becomes `count` participants. A count of one keeps its own key;
/// past one, each copy has `<key>_<n>` and keeps its row's key as `slot`. This is the one maker
/// of a copy's key, in one pass against the keys already in the run (`existing`), every given
/// key and every key it has made, so no two participants share a key: a row `guard` of two and
/// a row `guard_1` give `guard_1_2`, `guard_2` and `guard_1`. The run numbers their names apart
/// (`number_added`, `Run::new`).
pub(crate) fn keyed(existing: &[Participant], rows: Vec<(Participant, u64)>) -> Vec<Participant> {
    let mut taken: BTreeSet<String> = existing
        .iter()
        .map(|p| p.key.clone())
        .chain(rows.iter().map(|(one, _)| one.key.clone()))
        .collect();
    let mut made = Vec::new();
    for (one, count) in rows {
        if count <= 1 {
            made.push(one);
            continue;
        }
        for n in 1..=count {
            let mut key = format!("{}_{n}", one.key);
            let mut again = 2u64;
            while taken.contains(&key) {
                key = format!("{}_{n}_{again}", one.key);
                again += 1;
            }
            taken.insert(key.clone());
            let mut copy = one.clone();
            copy.slot = Some(one.key.clone());
            copy.key = key;
            made.push(copy);
        }
    }
    made
}
/// Numbered names, as the run gives duplicates when it starts. Names already in the fight
/// stay as the table knows them, so new creatures go on from the highest number.
fn number_added(existing: &[Participant], added: &mut [Participant]) {
    let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for p in added.iter() {
        counts.entry(p.name.clone()).or_default().1 += 1;
    }
    let mut used: std::collections::BTreeSet<String> =
        existing.iter().map(|p| p.name.clone()).collect();
    for p in added.iter_mut() {
        let base = p.name.clone();
        let taken = existing
            .iter()
            .filter_map(|other| number_in_name(&other.name, &base))
            .max();
        let (given, total) = counts.get_mut(&base).expect("counted above");
        *given += 1;
        let mut number = taken.unwrap_or(0).saturating_add(*given);
        let mut name = if taken.is_some() || *total > 1 {
            format!("{base} {number}")
        } else {
            base.clone()
        };
        // A name can look like another's number, and a field's id comes from a name.
        while used.contains(&name) && number < u64::MAX {
            number += 1;
            name = format!("{base} {number}");
        }
        used.insert(name.clone());
        p.name = name;
    }
}
#[derive(Clone, Copy)]
enum DraftInput {
    Row(usize, RowDraft),
    Creature,
    Outcome,
}

#[derive(Clone, Copy)]
enum RowDraft {
    Note,
    Tag,
    Effect,
    SetupTotal,
    InlineTotal,
    CorrectTotal,
    Rest,
}

impl Run {
    /// The run page can inspect the fight. Changes go through a command.
    ///
    /// ```
    /// fn round(run: &splat_encounters_ui::encounter_run::Run) -> u64 {
    ///     run.state().round
    /// }
    /// ```
    /// ```compile_fail
    /// fn advance(run: &mut splat_encounters_ui::encounter_run::Run) {
    ///     run.state().round += 1;
    /// }
    /// ```
    pub fn state(&self) -> &State {
        &self.fight.state
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_state(&mut self) -> &mut State {
        self.fight.count_step();
        &mut self.fight.state
    }
    pub fn syncs(&self) -> &BTreeMap<usize, crate::combat_sync::CombatSync> {
        &self.fight.syncs
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_only_sync(&mut self, row: usize) {
        self.fight.syncs.retain(|i, _| *i == row);
    }
    pub fn sync_editor(&mut self, index: usize) -> Option<&mut crate::combat_sync::CombatSync> {
        self.fight.syncs.get_mut(&index)
    }
    pub fn initiative(&self) -> &Initiative {
        &self.fight.initiative
    }
    pub fn revision(&self) -> &crate::design::memo::Revised<u64> {
        &self.fight.revision
    }
    pub(crate) fn set_sides(&mut self, sides: splat::content::sides::Sides) {
        self.fight.state.sides = sides;
    }
}

impl Run {
    pub fn new(
        name: String,
        participants: Vec<Participant>,
        setup_details: String,
    ) -> Result<Self, String> {
        let state = Fight::prepare(participants)?;
        Ok(Self::from_state(Uuid::new_v4(), name, state, setup_details))
    }

    fn from_state(id: Uuid, name: String, state: State, setup_details: String) -> Self {
        Self {
            page: RunPage {
                keyboard_row: None,
                focus_conditions: false,
                focus_begin: false,
                selected: 0,
                also: BTreeSet::new(),
                halved: BTreeSet::new(),
                panel: Panel::Encounter,
                focus_amount: false,
                effect_open: None,
                focus_other_effect: false,
                focus_heal: false,
                focus_tag: false,
                focus_note: false,
                scroll_to_selected: false,
                live_initiative: None,
                hide_panel: false,
                reading_column: false,
                lookup_open: false,
                wants_unend: None,
                lookup_request: None,
                close_lookup: false,
                wants_sign_in: false,
                wants_packages: false,
                wants_new_group: false,
                wants_group_editor: None,
                return_focus: false,
                notes_open: false,
                focus_outcome: false,
                sheet_page: 0,
                focus_field: None,
                focus_first_missing: true,
            },
            fight: Fight::new(state),
            name,
            id,
            source: None,
            roster_source: None,
            roster_stamp: None,
            roster_faults: Vec::new(),
            roster_fault_keys: BTreeMap::new(),
            roster_names: BTreeMap::new(),
            roster_names_revision: None,
            inspiration: None,
            dock: rolling::Dock::default(),
            casts: BTreeMap::new(),
            spent_inspiration: BTreeSet::new(),
            sheet_inspiration: BTreeMap::new(),
            recovery: Recovery::default(),
            draft_owner: id,
            portraits: BTreeMap::new(),
            portraits_read: None,
            arrival_words: None,
            arrival_lines: crate::difficulty::Kept::default(),
            arrival_lines_seen: None,
            #[cfg(any(test, feature = "test-support"))]
            arrival_counts: (0, 0),
            arrival_offer: ArrivalOffer::default(),
            reads_from: None,
            groups_read: crate::design::memo::Revised::new(()),
            scale_read: crate::design::memo::Revised::new(()),
            tie_choice: None,
            carried: None,
            automatic_hp: Vec::new(),
            rest_order: 0,
            standalone: None,
            recharged: None,
            note_fields: BTreeMap::new(),
            dice: String::new(),
            dice_error: None,
            outcome: String::new(),
            error: None,
            setup_details,
            dialog: Dialog::None,
            effect_fields: BTreeMap::new(),
            heal_fields: BTreeMap::new(),
            tag_fields: BTreeMap::new(),
            keep_party_synced: false,
            connected: false,
            simulate_connection: false,
            notice: None,
            notice_changes: 0,
            removed_steps: 0,
            notice_summary: None,
            inline_totals: BTreeMap::new(),
            correct_totals: BTreeMap::new(),
            recording_notice: None,
            copy_label: None,
            account_status: None,
            setup_inputs: BTreeMap::new(),
            continue_blocked: None,
            unend_refused: None,
            undo_refused: None,
            reopened: false,
            prep_refusal: None,
            content: None,
            for_note: None,
            copy_failure: None,
            sheet: None,
            sheet_for: None,
            groups: None,
            scale: None,
            creatures: Default::default(),
            planned: Default::default(),
            ad_hoc: ad_hoc::AdHoc::default(),
            group_totals: BTreeMap::new(),
            party: None,
            member_totals: BTreeMap::new(),
        }
    }
    /// Opened for this fight and closed again with nothing done.
    fn untouched_setup(&self) -> bool {
        self.fight.state.phase == Phase::Setup
            && self.fight.history.is_empty()
            && !self.reopened
            && !self.fight.undo_stopped
            && !self.has_inputs()
    }

    /// One list drives both the warning and the route back to its first field.
    fn draft_inputs(&self) -> Vec<DraftInput> {
        let mut inputs = Vec::new();
        for (index, p) in self.fight.state.participants.iter().enumerate() {
            let has_note = self
                .note_fields
                .get(&p.key)
                .is_some_and(|words| !words.is_empty());
            let has_tag = self
                .tag_fields
                .get(&p.key)
                .is_some_and(|words| words.trim() != p.tag);
            let has_effect = self
                .effect_fields
                .get(&p.key)
                .is_some_and(|field| !field.words.is_empty());
            let has_rest = self
                .fight
                .syncs
                .get(&index)
                .is_some_and(crate::combat_sync::CombatSync::preparing_rest);
            let setup = self.fight.state.phase == Phase::Setup
                && self
                    .setup_inputs
                    .get(&index)
                    .is_some_and(|words| Self::invalid_total(words));
            for (present, field) in [
                (has_note, RowDraft::Note),
                (has_tag, RowDraft::Tag),
                (has_effect, RowDraft::Effect),
                (setup, RowDraft::SetupTotal),
                (
                    self.inline_totals.contains_key(&p.key),
                    RowDraft::InlineTotal,
                ),
                (
                    self.correct_totals.contains_key(&p.key),
                    RowDraft::CorrectTotal,
                ),
                (has_rest, RowDraft::Rest),
            ] {
                if present {
                    inputs.push(DraftInput::Row(index, field));
                }
            }
        }
        if self.ad_hoc.has_input() {
            inputs.push(DraftInput::Creature);
        }
        if !self.ended() && !self.outcome.is_empty() {
            inputs.push(DraftInput::Outcome);
        }
        inputs
    }

    pub fn has_inputs(&self) -> bool {
        !self.draft_inputs().is_empty()
    }

    pub fn draft_fields(&self) -> String {
        let fields = self
            .draft_inputs()
            .into_iter()
            .map(|input| match input {
                DraftInput::Row(index, field) => {
                    let name = self.fight.state.participants[index].shown_name();
                    let field = match field {
                        RowDraft::Note => "DM note",
                        RowDraft::Tag => "tag",
                        RowDraft::Effect => "effect",
                        RowDraft::SetupTotal | RowDraft::CorrectTotal => "initiative",
                        RowDraft::InlineTotal => "roster initiative",
                        RowDraft::Rest => "rest",
                    };
                    format!("{field} for {name}")
                }
                DraftInput::Creature => {
                    let form = &self.ad_hoc;
                    let name = form
                        .picked
                        .as_ref()
                        .map_or(form.query.as_str(), |picked| picked.entry.name.as_str());
                    let mut fields = Vec::new();
                    for (typed, word) in [
                        (&form.count, "count"),
                        (&form.hp, "HP"),
                        (&form.ac, "AC"),
                        (&form.total, "initiative"),
                    ] {
                        if !typed.is_empty() {
                            fields.push(word);
                        }
                    }
                    if form.side.is_some() {
                        fields.push("side");
                    }
                    let mut label = if name.is_empty() {
                        "new creature".to_owned()
                    } else {
                        format!("new creature “{name}”")
                    };
                    if !fields.is_empty() {
                        label.push_str(&format!(" ({})", fields.join(", ")));
                    }
                    label
                }
                DraftInput::Outcome => "outcome".to_owned(),
            })
            .collect::<Vec<_>>();
        splat_campaign::and_list(&fields)
    }

    /// Return to a draft only on an explicit Keep running. Never act on it.
    pub fn review_draft(&mut self) {
        if self.ended() {
            return;
        }
        self.page.close_lookup = true;
        match self.draft_inputs().first().copied() {
            Some(DraftInput::Row(index, field)) => {
                self.select(index);
                self.page.focus_amount = false;
                self.page.panel = Panel::Record;
                match field {
                    RowDraft::Note => self.page.focus_note = true,
                    RowDraft::Tag => self.page.focus_tag = true,
                    RowDraft::Effect => {
                        self.page.panel = Panel::Conditions;
                        self.page.focus_other_effect = true;
                    }
                    RowDraft::SetupTotal => {
                        self.page.panel = Panel::Reference;
                        self.page.focus_field = Some(index);
                    }
                    RowDraft::InlineTotal => {
                        self.page.panel = Panel::Reference;
                        self.open_initiative(index);
                    }
                    RowDraft::CorrectTotal => self.page.focus_field = Some(index),
                    RowDraft::Rest => {}
                }
            }
            Some(DraftInput::Creature) => self.show_arrivals(),
            Some(DraftInput::Outcome) if self.fight.state.phase == Phase::Running => {
                self.show_dialog(Dialog::End);
            }
            _ => {}
        }
    }

    /// Removes the file of a setup nobody touched, only while it holds the bytes this run last
    /// read or saved (`file_batch::write`, the one conditional write). A file that changed
    /// stays, which is right for a file that holds nothing of the run. `Some(words)`: a fault
    /// the page shows (the system did not confirm the folder, or a file it could not put back).
    pub fn remove_untouched_setup(&self) -> Option<String> {
        use splat_campaign::file_batch::{OwnFile, Refusal, Written, remove_read};
        if !self.untouched_setup() {
            return None;
        }
        let storage = self.fight.storage.as_ref()?;
        let bytes = storage.baseline()?;
        match remove_read(&storage.path, bytes).forget_own(OwnFile::Generated) {
            Written::Done(()) | Written::Refused(Refusal::Changed | Refusal::Exists) => None,
            outcome => outcome.words(&storage.path),
        }
    }
    /// A row with explicit starting HP never enters this list, even if
    /// that HP happens to equal the last fight's value.
    pub(super) fn starting_hp(&mut self, rows: Vec<usize>, carry: Option<&Carry>) {
        let mut sheets = Vec::new();
        for index in rows {
            let p = &mut self.fight.state.participants[index];
            let sheet = (p.hp(), p.temporary_hp);
            if carry.is_some_and(|carry| p.carry_over(carry).is_some()) {
                sheets.push((index, sheet.0, sheet.1));
            }
            self.automatic_hp.push(SetupHp {
                index,
                sheet,
                assigned: SetupHp::values(p),
            });
        }
        if let Some(carry) = carry {
            self.note_carry(carry, sheets);
        }
    }

    /// A change of session while preparing a fresh fight is a single
    /// reversible step. Never write over a correction or a sheet update.
    pub fn switch_setup_session(&mut self, carry: Option<&Carry>) {
        if self.fight.state.phase != Phase::Setup
            || self.automatic_hp.is_empty()
            || self.keep_party_synced
        {
            return;
        }
        let mut commands = Vec::new();
        let mut sheets = Vec::new();
        self.automatic_hp.retain(|row| {
            let i = row.index;
            let p = &self.fight.state.participants[i];
            SetupHp::values(p) == row.assigned && !self.fight.syncs.contains_key(&i)
        });
        for row in &self.automatic_hp {
            let i = row.index;
            let mut next = self.fight.state.participants[i].clone();
            next.set_hp(row.sheet.0);
            next.temporary_hp = row.sheet.1;
            if carry.is_some_and(|carry| next.carry_over(carry).is_some()) {
                sheets.push((i, row.sheet.0, row.sheet.1));
            }
            if SetupHp::values(&next) != row.assigned {
                commands.push(Command::Health(i, next.hp(), next.max_hp));
                commands.push(Command::TempHp(i, next.temporary_hp));
            }
        }
        if !commands.is_empty() {
            if let Err(error) = self.hp_step(
                commands,
                SESSION_HP_STEP,
                "Starting HP changed with the session.",
            ) {
                self.error = Some(error);
                return;
            }
            for row in &mut self.automatic_hp {
                row.assigned = SetupHp::values(&self.fight.state.participants[row.index]);
            }
        }
        self.carried = carry.map(|carry| CarriedHp {
            saved: false,
            from: carry.from.clone(),
            sheets,
            missing: carry.missing.clone(),
            used_at: None,
        });
    }

    /// HP came from the last fight, not from the sheets, and the log says so.
    fn note_carry(&mut self, carry: &Carry, sheets: SheetValues) {
        self.rest_order = carry.rest_order;
        // A fight that cannot be read carries nothing, and the log must not say it did. A
        // restoring rest with no fight since gives full HP, in the rest's own words; `Last:`
        // uses the same lower-case step words as every other change.
        if !sheets.is_empty() {
            let (line, last) = if carry.full && carry.values.is_empty() {
                (REST_LOG.to_owned(), REST_STEP.to_owned())
            } else {
                (
                    format!("Party HP carried over from {}.", carry.from),
                    format!("party HP carried over from {}", carry.from),
                )
            };
            self.fight.state.log.push(line);
            self.fight.state.last_change = Some(last);
        }
        self.carried = Some(CarriedHp {
            saved: false,
            from: carry.from.clone(),
            sheets,
            missing: carry.missing.clone(),
            used_at: None,
        });
        self.changed();
    }
    /// A Setup saved now has already seen this rest; reopening must keep its saved HP.
    pub fn remember_rest(&mut self, order: u64) {
        if self.fight.state.phase == Phase::Setup && order > self.rest_order {
            self.rest_order = order;
            self.changed();
        }
    }

    /// Restore a Setup saved before this rest. Combat keeps its saved values.
    pub fn rest_saved_setup(&mut self, order: u64) {
        if self.fight.state.phase != Phase::Setup || order <= self.rest_order {
            return;
        }
        let mut saved = Vec::new();
        for (index, participant) in self.fight.state.participants.iter_mut().enumerate() {
            if is_player(participant) && participant.max_hp.is_some() {
                saved.push((index, participant.hp(), participant.temporary_hp));
                participant.set_hp(participant.max_hp);
                participant.temporary_hp = 0;
            }
        }
        // FM1: Splat made this fill, not the DM, so it is no Undo step: `Use the saved HP` is
        // the one way back. The rest came after every kept step, so each kept state gets the
        // same full HP, and Undo of an older step never takes the rest away with it.
        for state in self.fight.history.iter_mut().map(|step| &mut step.before) {
            for (index, _, _) in &saved {
                if let (Some(old), Some(now)) = (
                    state.participants.get_mut(*index),
                    self.fight.state.participants.get(*index),
                ) && old.name == now.name
                    && old.max_hp.is_some()
                {
                    old.set_hp(old.max_hp);
                    old.temporary_hp = 0;
                }
            }
        }
        self.fight.state.last_change = Some(REST_STEP.into());
        self.fight.state.log.push(REST_LOG.into());
        self.carried = Some(CarriedHp {
            saved: true,
            from: "the long rest".into(),
            sheets: saved,
            missing: Vec::new(),
            used_at: None,
        });
        self.rest_order = order;
        self.changed();
    }
    /// Keep one more Undo step: the state before it, its name, and whether a sheet made it.
    fn prune_casts(&mut self) {
        if self.casts.is_empty() {
            return;
        }
        let mut live = BTreeSet::new();
        for step in &self.fight.history {
            live.insert(step.id);
            if let Some(old) = &step.file.displaced {
                live.insert(old.step.id);
            }
        }
        if let Redo::Ready { steps, .. } = &self.fight.redo {
            live.extend(steps.iter().map(|step| step.id));
        }
        self.casts.retain(|id, _| live.contains(id));
    }

    /// Every step enters here, so the stack never holds more than the limit: the oldest goes.
    fn keep_step(&mut self, before: State, named: Named, from_sheet: bool) {
        // A new step ends what Redo held: its steps came before this one.
        self.fight.redo = Redo::None;
        self.undo_refused = None;
        self.fight.push_step(before, named, from_sheet);
        self.prune_casts();
    }
}

impl Fight {
    /// The step joins the Undo steps (`keep_step`, and Redo's own put-back).
    fn push_step(&mut self, before: State, (label, target): Named, from_sheet: bool) -> u64 {
        // The file holds the run from before the step only while no change waits to be saved.
        let file = match self.storage.as_ref().and_then(Storage::baseline) {
            Some(bytes) if !self.dirty => Before::Exact(bytes.clone()),
            _ => Before::Rebuilt(Rebuilt::NotOnDisk),
        };
        let displaced = (self.history.len() == undo::LIMIT).then(|| self.displace_oldest());
        let id = self.record_step();
        self.history.push(UndoStep {
            before,
            label,
            from_sheet,
            target,
            id,
            file: StepFile {
                before: file,
                displaced,
            },
        });
        self.bound_files(UNDO_MEMORY_BYTES);
        self.count_step();
        id
    }
    /// The oldest step leaves the history whole, for the step that pushes it out at the limit
    /// (`push_step`) to put back on its Undo. A step it had pushed out goes for good, so its
    /// own bytes stop being exact (`Rebuilt::Memory`).
    fn displace_oldest(&mut self) -> Box<Displaced> {
        let mut step = self.history.remove(0);
        let saved = self.saved_steps > 0;
        self.saved_steps = self.saved_steps.saturating_sub(1);
        let arrival = self.arrival_steps.get(&step.id).copied();
        let plan = self.plan_steps.contains(&step.id);
        self.end_step_result(step.id);
        if step.file.displaced.take().is_some() {
            step.file.before.rebuild(Rebuilt::Memory);
        }
        Box::new(Displaced {
            step,
            arrival,
            plan,
            saved,
        })
    }
    /// A step that a push dropped comes back as the oldest, when that push is undone
    /// (`take_back`).
    fn restore_displaced(&mut self, displaced: Displaced) {
        let Displaced {
            step,
            arrival,
            plan,
            saved,
        } = displaced;
        if let Some(arrival) = arrival {
            self.arrival_steps.insert(step.id, arrival);
        }
        if plan {
            self.plan_steps.insert(step.id);
        }
        self.history.insert(0, step);
        self.saved_steps += usize::from(saved);
    }
    /// Every kept file's bytes stop being exact for this reason (a change that is not a step,
    /// a sheet's update): the history's, the steps they put back, and Redo's.
    fn rebuild_all(&mut self, why: Rebuilt) {
        for file in self.history.iter_mut().map(|step| &mut step.file) {
            file.before.rebuild(why);
            if let Some(displaced) = file.displaced.as_mut() {
                displaced.step.file.before.rebuild(why);
            }
        }
        if let Redo::Ready { steps, .. } = &mut self.redo {
            for step in steps {
                step.file.rebuild(why);
            }
        }
    }
}

impl Run {
    /// A change of the run that is not a step: it waits to be saved, and no file's bytes from
    /// before it hold it, so every move from now on writes the run serialized.
    pub fn changed(&mut self) {
        self.fight.dirty = true;
        self.fight.rebuild_all(Rebuilt::Changed);
    }
    /// Keep a step that the DM took, which counts as play.
    fn keep_own_step(&mut self, before: State, named: Named, from_sheet: bool) {
        self.keep_step(before, named, from_sheet);
        self.fight.dm_steps += 1;
        self.move_offer(rolling::OfferMove::Step);
    }
}

impl Fight {
    /// Number a new step and keep its footer result: the store issues its order now. The
    /// step's number, for the step that joins the history.
    fn record_step(&mut self) -> u64 {
        let step = self.next_step;
        self.next_step += 1;
        self.step_results.record(StepResult {
            owner: StepOwner {
                run: self.results_scope,
                step,
            },
        });
        step
    }
    /// A step left the Undo stack (undone, dropped as the oldest, or taken out by a sheet's
    /// update): its result ends.
    fn end_step_result(&mut self, step: u64) {
        self.arrival_steps.remove(&step);
        self.plan_steps.remove(&step);
        self.step_results.owner_changed(&StepOwner {
            run: self.results_scope,
            step,
        });
    }
}

impl Run {
    /// The newest Undo step's footer result, the one a footer result of the newest step shows.
    pub fn newest_step_result(&self) -> Option<crate::design::results::Shown<'_, StepResult>> {
        self.fight.step_results.get(&StepOwner {
            run: self.fight.results_scope,
            step: self.newest_step_id()?,
        })
    }
    /// The newest Undo step's number in this run (`UndoStep::id`), if there is a step.
    fn newest_step_id(&self) -> Option<u64> {
        self.fight.history.last().map(|step| step.id)
    }
    /// What the newest Undo step was, when it was an arrival (`Arrival`).
    pub fn arrival_now(&self) -> Option<Arrival> {
        self.fight
            .arrival_steps
            .get(&self.newest_step_id()?)
            .copied()
    }
    /// How many Undo steps the run keeps.
    pub fn step_count(&self) -> usize {
        self.fight.history.len()
    }
    /// The newest Undo step's name, if there is one.
    pub fn last_step(&self) -> Option<&str> {
        self.fight.history.last().map(|step| step.label.as_str())
    }
    /// Where the long rest's saved-HP offer stands on a saved Setup. One function decides it,
    /// so the offer and its use cannot both hold. The fill is no Undo step, so this reads the
    /// state itself. Its owner is `carried`, which a close ends.
    ///
    /// - `Used`: this rest's `Use the saved HP` is the newest step, so its result and Undo
    ///   still apply. An older rest's use, still the newest label after a second rest, is not.
    /// - `Offered`: every hero the rest filled is at full HP with no temporary HP. Any change to
    ///   those heroes' HP ends the offer, and Undo of it brings it back.
    ///
    /// ```compile_fail
    /// // Two flags that could both be true are gone: one value says which holds.
    /// fn both(run: &splat_encounters_ui::encounter_run::Run) -> bool {
    ///     run.rest_filled_saved_hp() && run.saved_hp_used()
    /// }
    /// ```
    fn saved_hp(&self) -> SavedHp {
        let Some(carried) = self.carried.as_ref().filter(|carried| carried.saved) else {
            return SavedHp::None;
        };
        if carried.used_at == Some(self.fight.history.len())
            && self.last_step() == Some(SAVED_HP_STEP)
        {
            return SavedHp::Used;
        }
        let full = !carried.sheets.is_empty()
            && carried.sheets.iter().all(|(index, _, _)| {
                self.fight
                    .state
                    .participants
                    .get(*index)
                    .is_some_and(|p| p.hp() == p.max_hp && p.temporary_hp == 0)
            });
        if full {
            SavedHp::Offered
        } else {
            SavedHp::None
        }
    }
    /// Put back the HP the Setup had before the rest, as one named step that Undo takes back.
    /// The full HP stays in history, so the DM can return to it.
    fn use_saved_hp(&mut self) -> Result<(), String> {
        if self.saved_hp() != SavedHp::Offered {
            return Err("The party’s HP changed after the long rest.".into());
        }
        let mut commands = Vec::new();
        for (index, hp, temp) in self.carried.iter().flat_map(|carried| &carried.sheets) {
            let p = self
                .fight
                .state
                .participants
                .get(*index)
                .ok_or("A hero with saved HP is no longer in this run.")?;
            commands.push(Command::Health(*index, *hp, p.max_hp));
            commands.push(Command::TempHp(*index, *temp));
        }
        self.hp_step(commands, SAVED_HP_STEP, SAVED_HP_USED)?;
        let len = self.fight.history.len();
        if let Some(carried) = &mut self.carried {
            carried.used_at = Some(len);
        }
        Ok(())
    }

    fn hp_step(&mut self, commands: Vec<Command>, name: &str, summary: &str) -> Result<(), String> {
        let start = self.fight.state.log.len();
        self.apply(Command::FromSheets(commands))?;
        // One summary names the step before each hero's line. Undo takes the whole state back,
        // so the summary goes with it, like the long rest's own line.
        self.fight.state.log.insert(start, summary.into());
        if let Some(step) = self.fight.history.last_mut() {
            step.label = name.into();
            step.target = None;
        }
        self.fight.state.last_change = Some(name.into());
        Ok(())
    }
    /// The carried values that still differ from the sheets, as one step back to the sheets.
    fn back_to_sheets(&self) -> Option<(String, Command)> {
        let carried = self.carried.as_ref()?;
        if carried.saved && self.saved_hp() != SavedHp::Offered {
            return None;
        }
        let mut commands = Vec::new();
        for (index, hp, temp) in &carried.sheets {
            let p = self.fight.state.participants.get(*index)?;
            // Sync is reading the sheet itself, and these values may be older than that.
            let reading = self.fight.syncs.get(index).is_some_and(|sync| sync.ready());
            if !reading && (p.hp(), p.temporary_hp) != (*hp, *temp) {
                commands.push(Command::Health(*index, *hp, p.max_hp));
                commands.push(Command::TempHp(*index, *temp));
            }
        }
        (!commands.is_empty()).then(|| (carried.from.clone(), Command::FromSheets(commands)))
    }
    /// The fights whose HP could not be read, in words.
    fn carry_missing(&self) -> Option<String> {
        let carried = self.carried.as_ref()?;
        (!carried.missing.is_empty()).then(|| {
            format!(
                "Could not read the run of {}, so that fight’s HP did not carry over.",
                carried.missing.join(", ")
            )
        })
    }
    /// The read-aloud text and notes, and the setup's technical details, if a run has them.
    pub fn prep(&self) -> (&str, Option<&str>) {
        prep_parts(&self.setup_details)
    }
    /// The cursor retains the place to resume, even when its participant is away.
    pub fn current(&self) -> Option<usize> {
        (self.fight.state.phase == Phase::Running)
            .then(|| self.fight.state.order[self.fight.state.cursor])
            .filter(|&at| self.fight.state.participants[at].present)
    }
    /// NPCs with the same key share one `Roll NPCs` roll in this mode.
    fn roll_key(p: &Participant, grouping: Grouping) -> String {
        match grouping {
            // An encounter group that arrived together stays one roll. It joins
            // neither its like outside the group, nor another addition of itself.
            Grouping::Identical => match &p.added_from {
                Some(added) => added.instance.clone(),
                None => format!(
                    "{}:{}:{}:{}",
                    p.definition.id,
                    p.initiative_bonus.map_or(String::new(), |v| v.to_string()),
                    p.initiative_mode,
                    p.changes
                        .as_ref()
                        .map_or_else(String::new, |c| c.overrides.mechanics())
                ),
            },
            Grouping::Individual => p.key.clone(),
            Grouping::BySide => p.side.clone(),
            Grouping::Explicit => p.initiative_group.clone().unwrap_or_else(|| p.key.clone()),
        }
    }
    /// A shared roll is one block, including its first member.
    fn roll_block_first(state: &State, index: usize) -> usize {
        let p = &state.participants[index];
        state
            .order
            .iter()
            .copied()
            .find(|i| {
                let other = &state.participants[*i];
                *i == index
                    || (p.shared_roll.is_some()
                        && other.shared_roll == p.shared_roll
                        && other.initiative == p.initiative)
            })
            .unwrap_or(index)
    }

    fn roll_block_name(state: &State, p: &Participant) -> String {
        if p.shared_roll.is_some()
            && state
                .participants
                .iter()
                .filter(|other| {
                    other.shared_roll == p.shared_roll && other.initiative == p.initiative
                })
                .count()
                > 1
        {
            if let Some(origin) = &p.added_from {
                return origin.group.clone();
            }
            if p.shared_roll
                .as_deref()
                .is_some_and(|key| key.starts_with("side:"))
            {
                return crate::design::reader::human_label(&p.side);
            }
            return p.definition.name.clone();
        }
        p.name.clone()
    }

    /// What the tie line, Move button, result and Undo call an arrival: the name its `joined
    /// at` message uses. That is the group, or the creatures added by hand. When the roster
    /// has another group of that name, the first member tells them apart:
    /// `Rival Team (Rival Captain 2)`.
    fn arrival_name(state: &State, first: usize, before: &str) -> String {
        Self::arrival_parts(state, first, before).whole()
    }

    /// [`Self::arrival_name`] as its parts, so a shorter form gives up the member by data, never
    /// by reading parentheses back out of the words (#512: `Patrol (Goblin (East) 2)`).
    fn arrival_parts(state: &State, first: usize, before: &str) -> ArrivalName {
        let p = &state.participants[first];
        let alone = |group: String| ArrivalName {
            group,
            member: None,
        };
        let Some(origin) = &p.added_from else {
            return alone(Self::roll_block_name(state, p));
        };
        if origin.group.is_empty() {
            let names: Vec<_> = state
                .participants
                .iter()
                .filter(|other| {
                    other
                        .added_from
                        .as_ref()
                        .is_some_and(|a| a.instance == origin.instance)
                        && other.initiative == p.initiative
                })
                .map(|other| other.name.as_str())
                .collect();
            return alone(match names.as_slice() {
                [first @ .., last] if !first.is_empty() => {
                    format!("{} and {last}", first.join(", "))
                }
                _ => p.name.clone(),
            });
        }
        let twin = origin.group == before
            || state.participants.iter().any(|other| {
                other
                    .added_from
                    .as_ref()
                    .is_some_and(|a| a.group == origin.group && a.instance != origin.instance)
            });
        ArrivalName {
            group: origin.group.clone(),
            member: twin.then(|| p.name.clone()),
        }
    }

    /// What a total set in combat does to the turn order, in words.
    fn initiative_notice(
        state: &State,
        index: usize,
        total: i64,
        had: bool,
        acted: bool,
        roster_ties: bool,
    ) -> String {
        let name = &state.participants[index].shown_name();
        let at = state.order.iter().position(|i| *i == index);
        if at == Some(state.cursor) {
            if State::moves_after_turn(state).is_none() {
                return format!("{name} moved to\u{a0}{total}. The turn stays.");
            }
            if !state.participants[index].present {
                return format!("{name} moves to\u{a0}{total} when this turn ends.");
            }
            // Where the row goes when this turn ends, and whether that is in this round.
            let mut after = state.clone();
            let later = State::end_turn(&mut after, roster_ties).is_ok()
                && after.round == state.round
                && after
                    .order
                    .iter()
                    .position(|i| *i == index)
                    .is_some_and(|at| at >= after.cursor);
            return format!(
                "{name} moves to\u{a0}{total} when this turn ends. It acts {}.",
                if later {
                    "later this round"
                } else {
                    "next round"
                }
            );
        }
        let passed = at.is_some_and(|at| at < state.cursor);
        // An absent row has no turn to speak of until it returns.
        let when = if !state.participants[index].present {
            ""
        } else if passed {
            " It acts next round."
        } else if acted {
            " It acts again this round."
        } else {
            ""
        };
        // The change is done, so it says so in the past tense, as Arrivals does. FJ8: in
        // sentences, as every result is.
        let verb = if had { "moved to" } else { "joined at" };
        format!("{name} {verb}\u{a0}{total}.{when}")
    }
    /// The initiative of each new participant, and the words the log uses for it. They are
    /// new, so none of them is in `state` yet.
    fn group_initiative(
        state: &mut State,
        added: &mut [Participant],
        total: Option<i64>,
        grouping: Grouping,
    ) -> Result<String, String> {
        if let Some(total) = total {
            let shared = added[0].key.clone();
            added.iter_mut().for_each(|p| {
                p.initiative = Some(total);
                p.shared_roll = Some(shared.clone());
            });
            return Ok(format!("Initiative {total}, entered by the DM"));
        }
        fn roll(random: &mut Random, p: &Participant) -> Result<(i64, i64, i64), String> {
            let bonus = p.initiative_bonus.ok_or_else(|| {
                format!("{} has no initiative bonus. Type a total instead.", p.name)
            })?;
            let (die, total) = roll_initiative(random, bonus, p.initiative_mode)?;
            Ok((die, bonus, total))
        }
        let mut words = Vec::new();
        match grouping {
            Grouping::Identical | Grouping::Explicit => {
                let (die, bonus, total) = roll(&mut state.random, &added[0])?;
                let key = added[0].key.clone();
                added.iter_mut().for_each(|p| {
                    p.initiative = Some(total);
                    p.shared_roll = Some(key.clone());
                });
                words.push(format!(
                    "Shared roll {die} {} {} = {total}",
                    if bonus < 0 { "−" } else { "+" },
                    bonus.unsigned_abs()
                ));
            }
            Grouping::Individual => {
                for p in added.iter_mut() {
                    let (die, bonus, total) = roll(&mut state.random, p)?;
                    p.initiative = Some(total);
                    p.shared_roll = None;
                    words.push(format!(
                        "{}: {die} {} = {total}",
                        p.name,
                        crate::design::signed(bonus)
                    ));
                }
            }
            Grouping::BySide => {
                let mut sides: BTreeMap<String, i64> = BTreeMap::new();
                for p in added.iter_mut() {
                    if !sides.contains_key(&p.side) {
                        let held = state
                            .participants
                            .iter()
                            .filter(|other| other.npc && other.side == p.side)
                            .find_map(|other| other.initiative);
                        let total = match held {
                            Some(total) => {
                                words.push(format!("Joins {} at\u{a0}{total}", p.side));
                                total
                            }
                            None => {
                                let (die, bonus, total) = roll(&mut state.random, p)?;
                                words.push(format!(
                                    "{} rolled {die} {} = {total}",
                                    p.side,
                                    crate::design::signed(bonus)
                                ));
                                total
                            }
                        };
                        sides.insert(p.side.clone(), total);
                    }
                    p.initiative = sides.get(&p.side).copied();
                    p.shared_roll = Some(format!("side:{}", p.side));
                }
            }
        }
        Ok(words.join("; "))
    }
    fn join_group(
        state: &mut State,
        group: &RunGroup,
        total: Option<i64>,
        rule: &Initiative,
    ) -> Result<(String, String), String> {
        let grouping = rule.grouping;
        let waiting = State::moves_after_turn(state);
        if let Some(problem) = &group.problem {
            return Err(format!("{}: {problem}", group.name));
        }
        let instance = format!("group_{}", crate::hermetic::new_uuid().simple());
        let mut rows = Vec::new();
        for (at, member) in group.members.iter().enumerate() {
            let one = group_member(format!("{instance}_{}", at + 1), group, member, &instance)?;
            rows.push((one, member.count));
        }
        let mut added = keyed(&state.participants, rows);
        if added.is_empty() {
            return Err(format!("{} has no members.", group.name));
        }
        if state.participants.len() + added.len() > MAX_PARTICIPANTS {
            return Err(format!(
                "A run can hold {MAX_PARTICIPANTS} participants, and {} would pass that.",
                group.name
            ));
        }
        number_added(&state.participants, &mut added);
        let mut initiative = Self::group_initiative(state, &mut added, total, grouping)?;
        if let Some((p, total)) = added.iter().find_map(|new| {
            let total = new.initiative?;
            state
                .order
                .iter()
                .map(|i| &state.participants[*i])
                .rev()
                .find(|p| p.present && p.initiative == Some(total))
                .map(|p| (p, total))
        }) {
            initiative.push_str(&format!(
                ". Tied with {} at\u{a0}{total}, placed after",
                Self::roll_block_name(state, p)
            ));
        }
        let names: Vec<_> = added.iter().map(|p| p.name.clone()).collect();
        let first = state.participants.len();
        for p in &added {
            state.sides.admit(&p.side, &group.sides);
        }
        state.participants.extend(added);
        for index in first..state.participants.len() {
            state.order.push(index);
            if state.phase == Phase::Running {
                State::take_place_in_order(state, index, rule.roster_ties, waiting);
            }
        }
        if state.phase == Phase::Setup {
            State::sort_initiative(state, rule.roster_ties);
        }
        Ok((names.join(", "), initiative))
    }
    /// The dock's roll. It changes no game state, so it goes to the Log and is not an Undo
    /// step. Undo of an earlier step keeps its line, and the dice do not roll the same again.
    pub fn roll_dice(&mut self, expression: &str) -> Result<(), String> {
        let link = splat::content::dice_text::RollLink::Dice {
            label: String::new(),
            dice: expression.to_owned(),
        };
        let rolled = self.record(
            |random| crate::rolls::roll("DM", &link, crate::rolls::Mode::Normal, 0, random),
            |rolled| vec![rolled.line()],
        )?;
        self.standalone = Some(dock::StandaloneRoll::Dice(rolled));
        Ok(())
    }
    /// The recharge roll's result while its act is the DM's newest: a step, a roll or an Undo
    /// after it ends it (X4).
    pub fn recharge_result(&self) -> Option<&Recharged> {
        self.recharged
            .as_ref()
            .filter(|recharged| recharged.step == self.fight.dm_steps)
    }
    /// Roll on a table in a note. The run's log keeps the result, and its Undo takes it back.
    pub fn roll_table(
        &mut self,
        roll: crate::roll_table::TableRoll,
    ) -> Result<crate::roll_table::ResolvedRoll, String> {
        // Keep the dice advance inside the same undoable step as the Log line.
        let mut random = self.fight.state.random.clone();
        let result = roll.resolve(&mut random)?;
        self.apply(Command::TableRoll(TableStep {
            dice: roll.dice,
            random,
            line: result.line().to_owned(),
        }))?;
        Ok(result)
    }
    /// An NPC or a group joins the fight from outside the run page.
    pub fn add_group(&mut self, group: Arc<RunGroup>, total: Option<i64>) {
        if let Err(error) = self.apply(Command::AddGroup(group, total)) {
            self.error = Some(error);
        }
    }
    /// A planned group joins the fight from the DM screen's encounter tile, by the run's own
    /// add: one step, saved at once, so that its Undo (`undo_plan_join`) finds the run file's
    /// bytes from before it, as every step's (`step_files`). Its result is the step's
    /// (`plan_join_result`). A refusal is the caller's to say, where the DM pressed
    /// ([`JoinRefused`]): the run keeps nothing of it.
    pub fn join_from_plan(&mut self, group: Arc<RunGroup>) -> Result<(), JoinRefused> {
        let name = group.name.clone();
        let path = self
            .fight
            .storage
            .as_ref()
            .map(|storage| storage.path.to_path_buf());
        let saved = self.execute(Command::AddGroup(group, None))?;
        self.fight.plan_steps.extend(self.newest_step_id());
        let (Some(step), Some(path)) = (self.newest_step_id(), path) else {
            return Ok(());
        };
        self.fight.plan_join = Some(PlanJoin {
            step,
            name,
            path,
            saved,
        });
        Ok(())
    }
    /// The command chooses when it must reach disk. A group can also update a plan,
    /// so both entry points must know the write succeeded before reporting the arrival.
    fn execute(&mut self, command: Command) -> Result<Option<FileBytes>, JoinRefused> {
        use crate::design::results::{FailedAct, Fallback, Kind, Name, Thing};
        let Command::AddGroup(group, _) = &command else {
            let (staged, cast) = self.stage_step(command).map_err(JoinRefused::Words)?;
            self.commit_step(staged, cast);
            return Ok(None);
        };
        if let Some(why) = group.blocked_for(self.source) {
            return Err(JoinRefused::Words(why.to_owned()));
        }
        let name = &group.name;
        let act = FailedAct::NotAdded {
            what: Thing::new(
                Kind::Group,
                Name::new(name.as_str()).unwrap_or(Name::fallback(Fallback::ThisFight)),
            ),
            to: Name::new(self.name.as_str()).unwrap_or(Name::fallback(Fallback::ThisFight)),
        };
        // The file holds the run as it stands before the add, so its bytes are the ones the
        // Undo puts back: a run with changes not yet on disk, or with no file yet, is written
        // first, by the same write.
        if self
            .fight
            .storage
            .as_ref()
            .is_some_and(|storage| self.fight.dirty || storage.baseline().is_none())
        {
            self.on_disk_first(
                act.clone(),
                (),
                |run, campaign, ()| file_bytes(run.saved_form(campaign)).map(Bytes::New),
                |_, ()| {},
            )
            .map_err(JoinRefused::Typed)?;
        }
        // The add is worked out, written with the run, and only then is it the run's: a file
        // that changed on disk refuses it, and the roster and the tile show no group.
        let (staged, cast) = self.stage_step(command).map_err(JoinRefused::Words)?;
        self.on_disk_first(act, staged, Self::with_step, |run, staged| {
            run.commit_step(staged, cast)
        })
        .map_err(JoinRefused::Typed)
    }
    /// The run file's bytes with `staged` as its newest step: the Undo stack as `keep_step`
    /// leaves it (its oldest step gone at the limit), and the staged state.
    fn with_step(&self, campaign: Uuid, staged: &Staged) -> Result<Bytes, String> {
        let before = self.fight.state.clone();
        file_bytes(self.with_newest(campaign, &staged.next, before, &staged.named.0, false))
            .map(Bytes::New)
    }
    /// The run's file form with `after` as the run and `before` as its newest Undo step, named
    /// `label`: the Undo stack as `push_step` leaves it (its oldest step gone at the limit). A
    /// staged step's file (`with_step`) and a Redo's.
    fn with_newest(
        &self,
        campaign: Uuid,
        after: &State,
        before: State,
        label: &str,
        sheet: bool,
    ) -> Result<SavedRun, String> {
        let extra = (self.fight.history.len() + 1).saturating_sub(undo::LIMIT);
        let mut steps: Vec<_> = self.fight.history[extra..]
            .iter()
            .map(UndoStep::kept)
            .collect();
        steps.push(undo::Kept {
            before: &before,
            label,
            from_sheet: sheet,
        });
        self.saved_form_of(campaign, after, &steps)
    }
    /// The run file's baseline moves (`Storage::set_baseline`), with this run's join and
    /// newest step.
    fn baseline_moved(&mut self, bytes: Option<Bytes>) {
        let newest = self.newest_step_id();
        if let Some(storage) = self.fight.storage.as_mut() {
            storage.set_baseline(bytes, &mut self.fight.plan_join, newest);
        }
    }
    /// The Undo of a planned group's add, by its result's ticket, while its step is the newest:
    /// the run's one move (`travel`), which checks the run file, puts back the file's bytes
    /// from before the add and only then takes the group out. The run keeps a
    /// refusal for its result footer. An older ticket, or a join that a write of the
    /// file ended, does nothing.
    pub fn undo_plan_join(
        &mut self,
        ticket: crate::design::results::Ticket,
    ) -> Result<(), crate::design::results::Refusal> {
        let Some(join) = &self.fight.plan_join else {
            return Ok(());
        };
        let newest = self.newest_step_id() == Some(join.step);
        let ours = self
            .fight
            .step_results
            .get_by(&ticket)
            .is_some_and(|shown| shown.value().owner.step == join.step);
        if !newest || !ours {
            return Ok(());
        }
        let outcome = self.travel(Travel::Undo);
        self.undo_refused = outcome.as_ref().err().cloned();
        outcome
    }
    /// The newest step's footer result while that step joined a planned group from the
    /// encounter tile, with the group's name.
    pub fn plan_join_result(
        &self,
    ) -> Option<(crate::design::results::Shown<'_, StepResult>, &str)> {
        let join = self.fight.plan_join.as_ref()?;
        (self.newest_step_id() == Some(join.step))
            .then(|| self.newest_step_result())
            .flatten()
            .map(|shown| (shown, join.name.as_str()))
    }
    /// True while the ending is the newest Undo step. Undo then takes the ending away, so the
    /// run shows no second control for that.
    pub fn undo_continues(&self) -> bool {
        self.last_step() == Some(END_STEP)
    }
    /// True while Undo would take away an ending that came from the run file.
    fn undo_unends_saved(&self) -> bool {
        self.undo_continues() && self.fight.history.len() <= self.fight.saved_steps
    }
    /// Whether this run's encounter is still in the campaign. A run with no encounter, or with
    /// no index read yet, counts as present: only a known deletion changes words.
    fn encounter_exists(&self) -> bool {
        match (&self.content, self.source) {
            // A map lookup, so the ended view may ask every frame.
            (Some(index), Some(source)) => index
                .position(source)
                .is_some_and(|at| index.items[at].entry.kind == "encounter"),
            _ => true,
        }
    }
    /// The words that stand where Continue fight would be (`continue_reason`).
    pub fn continue_words(&self) -> Option<&'static str> {
        self.continue_blocked
            .map(|reason| continue_reason(reason, self.encounter_exists()))
    }
    /// Why Undo cannot take the ending away, as far as the app last worked it out.
    pub fn undo_blocked(&self) -> Option<&'static str> {
        self.continue_blocked.filter(|_| self.undo_unends_saved())
    }
    /// Make this ended fight live again, if `continue_blocked` allows it now, with the
    /// Timeline read first if it changed on disk. If it changed under a Timeline edit that is
    /// not saved yet, the act refuses until that save settles it. Continue fight takes the ending away as one
    /// named step that Undo puts back; Undo takes back an ending from the run file. Play goes
    /// on from the turn the fight ended on, and sync starts again by the rule for a resumed
    /// run. Otherwise the run says why and stays ended.
    pub fn unend(&mut self, act: Unend, timeline: &mut crate::timeline::Book) {
        if !self.ended() {
            return;
        }
        let current = timeline.read_if_changed();
        self.continue_blocked = if current {
            continue_blocked(timeline.events(), timeline.unreadable().is_none(), self.id)
        } else {
            Some(CONTINUE_DISK_CHANGED)
        };
        let exists = self.encounter_exists();
        self.unend_refused = self
            .continue_blocked
            .map(|reason| (reason, exists, self.unend_refusal(act, reason)));
        if self.continue_blocked.is_some() {
            return;
        }
        match act {
            Unend::Continue => self.run_command(Command::Continue),
            Unend::Undo if self.undo_unends_saved() => self.undo_said(),
            Unend::Undo => {}
        }
    }
    /// The typed answer to a refused `act` for `reason` (issue #507, ruling M7). It keeps the
    /// Timeline's read diagnosis: a file Splat cannot read is an error; a file that changed under
    /// an unsaved edit is a warning, settled on the Timeline page; the run rule's answer comes
    /// from `Refusal::run_rule`, which ends at its cause once the encounter is deleted.
    fn unend_refusal(&self, act: Unend, reason: &'static str) -> crate::design::results::Refusal {
        use crate::design::results::{
            Cause, FailedAct, Fallback, File, Name, Recovery, Refusal, RunRule, Step,
        };
        let fight = Name::new(self.name.as_str()).unwrap_or(Name::fallback(Fallback::ThisFight));
        let act = match act {
            Unend::Continue => FailedAct::NotContinued { fight },
            Unend::Undo => FailedAct::EndingNotUndone { fight },
        };
        match reason {
            CONTINUE_NEEDS_TIMELINE => Refusal::new(
                act,
                Cause::Unreadable(File::Timeline),
                Recovery::First(Step::FixTimeline),
            ),
            CONTINUE_DISK_CHANGED => Refusal::new(
                act,
                Cause::Conflict(File::Timeline),
                Recovery::First(Step::SettleTimeline),
            ),
            CONTINUE_NO_EVENT => {
                Refusal::run_rule(act, RunRule::NotOnTimeline, self.encounter_exists())
            }
            _ => Refusal::run_rule(act, RunRule::LaterPlayed, self.encounter_exists()),
        }
    }
    /// Each frame, and after the app works the rule out again: the last refused act's answer
    /// ends unless the rule still gives the reason it answered and the fight's encounter is
    /// still as it was (deleted or there), so a restored encounter's answer never says it was
    /// deleted (review of PR 666).
    pub fn answer_still_stands(&mut self) {
        let exists = self.encounter_exists();
        if self
            .unend_refused
            .as_ref()
            .is_some_and(|(reason, existed, _)| {
                self.continue_blocked != Some(*reason) || *existed != exists
            })
        {
            self.unend_refused = None;
        }
    }

    /// The rule's answer while Timeline.md changed on disk under an edit that waits for its
    /// save: Splat cannot be sure which fight was played last, as `unend` finds it.
    pub(crate) const UNSETTLED: &'static str = CONTINUE_DISK_CHANGED;
    /// The outcome of the ending that the newest Continue fight took away, for the next
    /// ending to start from. It is read from the Undo steps, which the run file keeps, so it
    /// is the same after a close and a restart. None when that ending gave no outcome.
    fn outcome_before_continue(&self) -> Option<&str> {
        let step = self
            .fight
            .history
            .iter()
            .rfind(|step| step.label == CONTINUE_STEP)?;
        match &step.before.phase {
            Phase::Ended { outcome } if !outcome.is_empty() => Some(outcome),
            _ => None,
        }
    }
    /// The Log as plain text in story order, oldest first, under the fight's name: what
    /// `Copy log` puts on the clipboard. The Log panel shows the newest first.
    pub fn log_text(&self) -> String {
        let mut text = format!("{}\n", self.name);
        for line in &self.fight.state.log {
            text.push('\n');
            text.push_str(line);
        }
        text
    }
    /// This run's own id, the same in every frame and every save.
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// Unsubmitted words belong to the saved fight. Opening the fight can fill
    /// a field but never plays a command, changes its history or sends a rest.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        if self
            .fight
            .storage
            .as_ref()
            .is_none_or(|file| Some(file.campaign) != drafts.campaign())
        {
            return;
        }
        let owner = format!("run/{}", self.id);
        if self.draft_owner != self.id {
            drafts.move_prefix(&format!("run/{}/", self.draft_owner), &format!("{owner}/"));
            self.draft_owner = self.id;
        }
        for (index, p) in self.fight.state.participants.iter().enumerate() {
            let row = format!("{owner}/{}/{}", p.definition.id, p.key);
            let key = format!("{row}/note");
            if let Some((mut before, words)) = drafts.restore::<(String, String)>(&key) {
                // A crash between Add note and the next checkpoint can leave
                // the draft of a line that already reached the run.
                Self::append_note(&mut before, &words);
                if p.notes != before {
                    self.note_fields.entry(p.key.clone()).or_insert(words);
                }
            }
            let note = self
                .note_fields
                .get(&p.key)
                .filter(|words| !words.is_empty());
            // Keep a submitted line until the run has actually saved.
            if note.is_some() || !self.fight.dirty {
                drafts.keep(&key, note.map(|words| (&p.notes, words)));
            }
            let setup = format!("{row}/initiative");
            if self.fight.state.phase == Phase::Setup
                && let Some(words) = drafts.restore::<String>(&setup)
                && Self::invalid_total(&words)
            {
                self.setup_inputs.entry(index).or_insert(words);
            }
            drafts.keep(
                &setup,
                self.setup_inputs
                    .get(&index)
                    .filter(|text| Self::invalid_total(text)),
            );
            for (suffix, totals) in [
                ("inline-total", &mut self.inline_totals),
                ("correct-total", &mut self.correct_totals),
            ] {
                let key = format!("{row}/{suffix}");
                if let Some(words) = drafts.restore::<String>(&key)
                    && Self::total_pending(&words, p.initiative)
                {
                    totals.entry(p.key.clone()).or_insert(words);
                }
                drafts.keep(&key, totals.get(&p.key));
            }
            let tag = format!("{row}/tag");
            if let Some(words) = drafts.restore::<String>(&tag)
                && words.trim() != p.tag
            {
                self.tag_fields.entry(p.key.clone()).or_insert(words);
            }
            drafts.keep(
                &tag,
                self.tag_fields
                    .get(&p.key)
                    .filter(|words| words.trim() != p.tag),
            );
            let effect = format!("{row}/effect");
            if let Some(words) = drafts.restore(&effect) {
                let field = self.effect_fields.entry(p.key.clone()).or_default();
                if field.words.is_empty() {
                    field.words = words;
                }
            }
            drafts.keep(
                &effect,
                self.effect_fields
                    .get(&p.key)
                    .map(|field| &field.words)
                    .filter(|words| !words.is_empty()),
            );
            if let Some(sync) = self.fight.syncs.get_mut(&index) {
                sync.recover_rest(drafts, &row);
            }
        }
        self.ad_hoc.recover(
            drafts,
            &format!("{owner}/arrival"),
            &self.fight.state,
            !self.fight.dirty,
        );
        let outcome = format!("{owner}/outcome");
        if self.ended() && self.fight.dirty {
            return;
        }
        if !self.ended()
            && self.outcome.is_empty()
            && let Some(words) = drafts.restore(&outcome)
        {
            self.outcome = words;
        }
        drafts.keep(
            &outcome,
            (!self.ended() && !self.outcome.is_empty()).then_some(&self.outcome),
        );
    }

    fn append_note(notes: &mut String, words: &str) {
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.push_str(words.trim());
    }

    pub fn ended(&self) -> bool {
        matches!(self.fight.state.phase, Phase::Ended { .. })
    }
    /// The sides in this run, in the order they first appear.
    pub fn side_names(&self) -> Vec<String> {
        let mut sides = Vec::new();
        for participant in &self.fight.state.participants {
            if !sides.contains(&participant.side) {
                sides.push(participant.side.clone());
            }
        }
        sides
    }
    pub fn arrivals_in_run(&self) -> BTreeMap<Uuid, (usize, Option<i64>)> {
        self.fight
            .state
            .participants
            .iter()
            .enumerate()
            .filter_map(|(index, p)| {
                Some((p.added_from.as_ref()?.group_id?, (index, p.initiative)))
            })
            .collect()
    }
    pub fn select_arrival(&mut self, index: usize) {
        if index < self.fight.state.participants.len() {
            self.select(index);
            self.page.panel = Panel::Reference;
            self.page.scroll_to_selected = true;
        }
    }
    pub fn apply(&mut self, command: Command) -> Result<(), String> {
        self.execute(command)
            .map(|_| ())
            .map_err(|error| match error {
                JoinRefused::Words(words) => words,
                JoinRefused::Typed(reason) => reason.words().as_str().to_owned(),
            })
    }

    /// A step worked out on a copy of the state, with what its commit needs: nothing of the run
    /// shows it yet (`commit_step` makes it the run's). A failed command changes nothing but
    /// the roster's read on Begin and the merge of typed initiative digits, neither a step of
    /// the DM's.
    fn stage_step(&mut self, command: Command) -> Result<(Staged, Option<rolling::Cast>), String> {
        if matches!(command, Command::Begin) {
            self.roster_stamp = None;
            self.refresh_roster_faults();
            if let Some(reason) = self.setup_blocked() {
                return Err(reason);
            }
        }
        // Merge typed digits of one initiative into one undo step.
        let initiative_edit = match &command {
            // Typed digits merge only in setup. In combat a total is set once, as one step.
            Command::Initiative(index, _) if self.fight.state.phase == Phase::Setup => Some(*index),
            _ => None,
        };
        // The step's own digits merge into it: no Undo of the DM's, so no file to check. The
        // merged step keeps the file's bytes from before its first digit.
        let merged = if initiative_edit.is_some() && initiative_edit == self.fight.last_initiative {
            self.take_back()
        } else {
            None
        };
        let results = self.save_results(&command);
        let cast = self
            .finished_cast(&results)
            .or_else(|| self.retired_cast(&command));
        let mut staged = self.fight.stage(command, results)?;
        staged.merged = merged;
        staged.initiative_edit = initiative_edit;
        Ok((staged, cast))
    }
}

impl Fight {
    fn stage(
        &self,
        command: Command,
        roll_results: Vec<(usize, String)>,
    ) -> Result<Staged, String> {
        if matches!(self.state.phase, Phase::Ended { .. })
            && !matches!(command, Command::Loot(_) | Command::Continue)
        {
            return Err("This encounter has ended. Continue the fight to change it.".into());
        }
        let (undo_label, target) = self.describe_named(&command);
        let damage: BTreeMap<usize, i64> = rolling::damage_shares(&command).into_iter().collect();
        // Work on a copy so failed commands cannot partly change the run or dice stream.
        let began = matches!(command, Command::Begin);
        let arrival = match &command {
            Command::AddCreature(..) => Some(Arrival::Creature),
            Command::AddGroup(..) | Command::MemberJoins(..) => Some(Arrival::Joined),
            Command::MoveArrivalBefore(..) => Some(Arrival::Moved),
            _ => None,
        };
        let follow_turn = command.starts_turn();
        let roster_ties = self.initiative.roster_ties;
        // Who it was, and whether its turn this round had come, before the change.
        let live_initiative = match &command {
            Command::Initiative(index, Some(total)) if self.state.phase == Phase::Running => {
                let had = self
                    .state
                    .participants
                    .get(*index)
                    .is_some_and(|p| p.initiative.is_some());
                let acted = self
                    .state
                    .order
                    .iter()
                    .position(|i| i == index)
                    .is_some_and(|at| at < self.state.cursor);
                Some((*index, *total, had, acted))
            }
            _ => None,
        };
        let mut next = self.state.clone();
        let mut recharged = None;
        let label = match command {
            Command::RollNpcs(grouping) => {
                if next.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                let mut group_order = Vec::new();
                // A creature group on its score takes the score, never a roll.
                let mut scored: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                for (i, p) in next.participants.iter().enumerate().filter(|(_, p)| p.npc) {
                    if p.initiative_by == start::InitiativeBy::Score {
                        scored
                            .entry(Run::roll_key(p, Grouping::Identical))
                            .or_default()
                            .push(i);
                        continue;
                    }
                    let key = Run::roll_key(p, grouping);
                    if !groups.contains_key(&key) {
                        group_order.push(key.clone());
                    }
                    groups.entry(key).or_default().push(i);
                }
                if groups.is_empty() && scored.is_empty() {
                    return Err("No NPCs are marked for initiative.".into());
                }
                let mut results = Vec::new();
                for rows in scored.values() {
                    results.push(start::take_scores(&mut next, rows)?);
                }
                for group in group_order {
                    let members = &groups[&group];
                    let leader = &next.participants[members[0]];
                    let bonus = leader
                        .initiative_bonus
                        .ok_or_else(|| format!("Set an initiative bonus for {}.", leader.name))?;
                    let (die, total) =
                        roll_initiative(&mut next.random, bonus, leader.initiative_mode)?;
                    let names: Vec<_> = members
                        .iter()
                        .map(|i| next.participants[*i].shown_name())
                        .collect();
                    results.push(format!(
                        "{}: {die} {} = {total}",
                        names.join(", "),
                        crate::design::signed(bonus)
                    ));
                    let roll_key = next.participants[members[0]].key.clone();
                    for i in members {
                        next.participants[*i].shared_roll = Some(roll_key.clone());
                        next.participants[*i].initiative = Some(total);
                    }
                }
                State::sort_initiative(&mut next, roster_ties);
                format!(
                    "NPC initiative — {}. {}",
                    grouping.label(),
                    results.join("; ")
                )
            }
            Command::InitiativeBy(index, by) => {
                let line = start::initiative_by(&mut next, index, by)?;
                State::sort_initiative(&mut next, roster_ties);
                line
            }
            Command::HpBy(index, by) => {
                if let Some(reason) = self.hp_choice_refusal(index, by) {
                    return Err(reason);
                }
                start::hp_by(&mut next, index, by)?
            }
            Command::Begin => next.begin(roster_ties)?,
            Command::Next => next.next_turn(roster_ties)?,
            Command::MoveArrivalBefore(first, before) => {
                if first >= next.participants.len()
                    || before >= first
                    || !next.participants[before].present
                    || next.participants[first].initiative != next.participants[before].initiative
                {
                    return Err("Choose a present participant with the same initiative.".into());
                }
                let before = Run::roll_block_first(&next, before);
                let target = Run::roll_block_name(&next, &next.participants[before]);
                let current = (next.phase == Phase::Running).then(|| next.order[next.cursor]);
                let waits = next.phase == Phase::Running
                    && next
                        .order
                        .iter()
                        .position(|i| *i == before)
                        .is_some_and(|at| at <= next.cursor);
                let instance = next
                    .participants
                    .get(first)
                    .and_then(|p| p.added_from.as_ref())
                    .map(|a| a.instance.clone())
                    .ok_or("This arrival is no longer here.")?;
                let members: Vec<_> = next
                    .order
                    .iter()
                    .copied()
                    .filter(|i| {
                        next.participants[*i]
                            .added_from
                            .as_ref()
                            .is_some_and(|a| a.instance == instance)
                            && next.participants[*i].initiative
                                == next.participants[before].initiative
                    })
                    .collect();
                next.order.retain(|i| !members.contains(i));
                let at = next
                    .order
                    .iter()
                    .position(|i| *i == before)
                    .ok_or("This participant is no longer here.")?;
                next.order.splice(at..at, members);
                if let Some(current) = current {
                    next.cursor = next
                        .order
                        .iter()
                        .position(|i| *i == current)
                        .unwrap_or(next.cursor);
                }
                // FH6: the arrival as its `joined at` result names it. FI4: the row it passed
                // by its own name (never its group's, which can be the arrival's too), in
                // sentences.
                format!(
                    "{} moved before {} at\u{a0}{}.{}",
                    Run::arrival_name(&next, first, &target),
                    next.participants[before].shown_name(),
                    display(next.participants[before].initiative),
                    if waits { " It acts next round." } else { "" }
                )
            }
            Command::Move(from, to) => {
                if self.initiative.roster_ties {
                    return Err("This campaign resolves initiative ties in roster order.".into());
                }
                if next.phase != Phase::Setup || from >= next.order.len() || to >= next.order.len()
                {
                    return Err("Set turn order before combat begins.".into());
                }
                let a = next.order[from];
                let b = next.order[to];
                if next.participants[a].initiative != next.participants[b].initiative {
                    return Err(
                        "Change initiative totals to move across different initiatives.".into(),
                    );
                }
                next.order.swap(from, to);
                "DM changed tied initiative order.".into()
            }
            Command::End(outcome) => next.end(outcome)?,
            Command::Continue => next.continue_fight()?,
            Command::AddGroup(group, total) => {
                let first = next.participants.len();
                let (added, initiative) =
                    Run::join_group(&mut next, &group, total, &self.initiative)?;
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.round = next.round;
                    }
                }
                format!("{GROUP_ADDED}{} added: {added}. {initiative}.", group.name)
            }
            Command::AddCreature(group, total) => {
                let first = next.participants.len();
                let (added, initiative) =
                    Run::join_group(&mut next, &group, total, &self.initiative)?;
                // There is no group to have arrived with.
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.group.clear();
                    }
                }
                format!("{ONE_ADDED}{added}. {initiative}.")
            }
            Command::MemberJoins(group, total, carry) => {
                let first = next.participants.len();
                // A player rolls their own initiative: a blank total is never a side's or a
                // group's shared total.
                let own = Initiative {
                    grouping: Grouping::Individual,
                    ..self.initiative.clone()
                };
                let (added, initiative) = Run::join_group(&mut next, &group, total, &own)?;
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.group.clear();
                        from.round = next.round;
                    }
                    if let Some(carry) = &carry {
                        p.carry_over(carry);
                    }
                }
                format!("{MEMBER_JOINED}{added}. {initiative}.")
            }
            Command::Several(commands) | Command::FromSheets(commands) => {
                let mut lines = commands
                    .into_iter()
                    .map(|command| Run::participant_command(&mut next, command, roster_ties))
                    .collect::<Result<Vec<_>, _>>()?;
                let last = lines.pop().ok_or("Choose a target first.")?;
                next.log.append(&mut lines);
                last
            }
            Command::TableRoll(roll) => {
                next.random = roll.random;
                roll.line
            }
            Command::ConcSave(row, made) => next.record_conc_save(row, made)?,
            Command::Recharge(index, at) => {
                let done = effect::press(&mut next, index, at, effect::Move::Recharge)?;
                recharged = done.roll;
                done.line
            }
            Command::Refill(index, at) => {
                effect::press(&mut next, index, at, effect::Move::Refill)?.line
            }
            Command::Loot(rolls) => {
                let mut lines = loot::roll(&mut next, rolls)?;
                let last = lines.pop().ok_or("Choose a loot roll first.")?;
                next.log.append(&mut lines);
                last
            }
            other => Run::participant_command(&mut next, other, roster_ties)?,
        };
        // The sheet decides the maximum while sync reads it, and sync cannot write one. A step
        // of any kind whose maximum could not stay is refused here, with the reason, not
        // replaced at the next tick (`sheet_max_refusal`).
        if let Some(reason) = self.sheet_max_refusal(&next) {
            return Err(reason);
        }
        // The one rule for a fight's state (`State::unfit_for_combat`): a step that would leave
        // someone here without valid HP is refused, so the loader can always read what the fight
        // allowed.
        if next.phase != Phase::Setup
            && let Some(reason) = next.unfit_for_combat()
        {
            return Err(format!("{reason} {SET_HP_FIRST}"));
        }
        next.log.push(label);
        // A new turn ends the results of the last one; a save's damage step records its own.
        if follow_turn {
            next.roll_results.clear();
        }
        next.roll_results.extend(roll_results);
        next.take_damage(damage);
        next.last_change = Some(Run::change_with_result(
            &next,
            &undo_label,
            target.as_deref(),
        ));
        Ok(Staged {
            next,
            named: (undo_label, target),
            recharged,
            began,
            follow_turn,
            roster_ties,
            live_initiative,
            initiative_edit: None,
            arrival,
            merged: None,
        })
    }

    fn commit(&mut self, staged: Staged) -> u64 {
        let before = std::mem::replace(&mut self.state, staged.next);
        self.redo = Redo::None;
        let id = self.push_step(before, staged.named, false);
        if let (Some(merged), Some(step)) = (staged.merged, self.history.last_mut()) {
            step.file.before = merged;
        }
        if let Some(arrival) = staged.arrival {
            self.arrival_steps.insert(id, arrival);
        }
        self.last_initiative = staged.initiative_edit;
        self.dm_steps += 1;
        self.dirty = true;
        id
    }
}

impl Run {
    fn commit_step(&mut self, mut staged: Staged, cast: Option<rolling::Cast>) {
        let recharged = staged.recharged.take();
        let began = staged.began;
        let follow_turn = staged.follow_turn;
        let roster_ties = staged.roster_ties;
        let live_initiative = staged.live_initiative;
        let was_ended = self.ended();
        let id = self.fight.commit(staged);
        self.prune_casts();
        self.undo_refused = None;
        self.notice = None;
        self.dock.reroll = None;
        self.move_offer(rolling::OfferMove::Step);
        if self.ended() && !was_ended {
            self.page.panel = Panel::Log;
        }
        // X4: a recharge roll's result, which this act owns; the dice field's last total gives
        // its place to it.
        if let Some(roll) = recharged {
            self.forget_copy();
            self.standalone = None;
            self.recharged = Some(Recharged {
                die: i64::from(roll.die),
                name: roll.name,
                words: roll.words,
                step: self.fight.dm_steps,
            });
        }
        if let Some(cast) = cast {
            self.casts.insert(id, cast);
            self.end_cast();
        }
        if began {
            self.page.panel = Panel::Reference;
        }
        self.notice_summary = None;
        if let Some((index, total, had, acted)) = live_initiative {
            self.notice = Some(Self::initiative_notice(
                &self.fight.state,
                index,
                total,
                had,
                acted,
                roster_ties,
            ));
        }
        if follow_turn {
            self.follow_turn();
        }
        self.error = None;
    }

    /// The old turn's targets end even when a strip action or Redo moved the turn.
    fn follow_turn(&mut self) {
        if let Some(current) = self.current() {
            self.page.selected = current;
        }
        self.page.scroll_to_selected = true;
        self.dock.amount.clear();
        self.clear_targets();
        self.dock.step(rolling::Move::Turn);
    }

    pub fn hp_choice_refusal(&self, index: usize, by: start::HpBy) -> Option<String> {
        self.fight.hp_choice_refusal(index, by)
    }
}

impl Fight {
    /// Why this step's state cannot stand: a row whose linked sheet decides its maximum HP
    /// (sync reads it) would get another maximum. The one check for every command that
    /// changes a maximum.
    fn sheet_max_refusal(&self, next: &State) -> Option<String> {
        self.syncs
            .iter()
            .filter(|(_, sync)| sync.ready())
            .any(|(index, sync)| {
                let now = self.state.participants.get(*index).and_then(|p| p.max_hp);
                let then = next.participants.get(*index).and_then(|p| p.max_hp);
                then != now && then != sync.max_hp()
            })
            .then(|| MAX_FROM_SHEET.to_owned())
    }
    /// Why the rows of the creature of the row at `index` cannot take their HP this way: a
    /// row's own reason (`start::creature_hp_refusal`), or a linked sheet that decides a row's
    /// maximum and would not keep the new one. The menu shows it, and the step refuses with it
    /// before it changes any row.
    fn hp_choice_refusal(&self, index: usize, by: start::HpBy) -> Option<String> {
        start::creature_hp_refusal(&self.state, index, by).or_else(|| {
            start::creature_rows(&self.state, index)
                .into_iter()
                .any(|i| {
                    self.syncs.get(&i).is_some_and(|sync| {
                        sync.ready()
                            && (by == start::HpBy::Rolled
                                || sync.max_hp() != start::average_hp(&self.state.participants[i]))
                    })
                })
                .then(|| MAX_FROM_SHEET.to_owned())
        })
    }
}

impl Run {
    fn participant_command(
        state: &mut State,
        command: Command,
        roster_ties: bool,
    ) -> Result<String, String> {
        // Found before the change, which can make a neighbour of the current row look out of
        // place.
        let waiting = State::moves_after_turn(state);
        // The Log's word for an entry: an effect has a time, uses or a recharge.
        let kind = |c: &Condition| if c.is_effect() { "Effect" } else { "Condition" };
        let index = match &command {
            Command::Npc(i, ..)
            | Command::RollMode(i, ..)
            | Command::Health(i, ..)
            | Command::TempHp(i, ..)
            | Command::Damage(i, ..)
            | Command::Heal(i, ..)
            | Command::Initiative(i, ..)
            | Command::RollInitiative(i)
            | Command::Bonus(i, ..)
            | Command::Presence(i, ..)
            | Command::Condition(i, ..)
            | Command::RemoveCondition(i, ..)
            | Command::Spend(i, ..)
            | Command::Concentration(i, ..)
            | Command::Concentrate(i, ..)
            | Command::DeathSaves(i, ..)
            | Command::Note(i, ..)
            | Command::Tag(i, ..) => *i,
            _ => return Err("Invalid participant command.".into()),
        };
        // A use spent, through the effect's one move function (`effect::Move::Spend`).
        if let Command::Spend(_, at) = command {
            let line = effect::press(state, index, at, effect::Move::Spend)?.line;
            return Ok(format!(
                "{}: {line}",
                state.participants[index].shown_name()
            ));
        }
        // Typed words name a participant by name; the effect keeps that participant's key.
        let typed = match &command {
            Command::Condition(_, typed) => Some(Condition::read_for(typed, |name| {
                state
                    .participants
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .map(|p| p.key.clone())
            })?),
            _ => None,
        };
        let p = state
            .participants
            .get_mut(index)
            .ok_or("Participant is missing.")?;
        let change = match command {
            Command::Npc(_, value) => {
                if state.phase != Phase::Setup {
                    return Err("Set NPC control before combat.".into());
                }
                p.npc = value;
                format!("NPC control: {value}.")
            }
            Command::RollMode(_, value) => {
                if state.phase != Phase::Setup || !(-1..=1).contains(&value) {
                    return Err("Set initiative roll mode before combat.".into());
                }
                p.initiative_mode = value;
                format!("Initiative mode: {}.", mode_label(value))
            }
            Command::Tag(_, typed) => {
                let tag = start::tag_words(&typed)?;
                if tag == p.tag {
                    return Err("The row already has this tag.".into());
                }
                p.tag = tag;
                if p.tag.is_empty() {
                    "Tag removed.".into()
                } else {
                    format!("Tagged “{}”.", p.tag)
                }
            }
            Command::Health(_, hp, max) => {
                p.set_health(hp, max).map_err(|reason| {
                    let name = p.shown_name();
                    match max {
                        Some(limit) if limit > 0 => format!("{name} needs 0 to {limit} HP."),
                        _ => format!("{name} · {reason}"),
                    }
                })?;
                format!("HP set to {}, maximum {}.", display(hp), display(max))
            }
            Command::TempHp(_, amount) => {
                p.set_temporary_hp(amount)?;
                format!("Temporary HP replaced with {amount}.")
            }
            Command::Damage(_, amount) => {
                let (absorbed, remaining) = p.damage(amount)?;
                let taken_by_temp = if absorbed > 0 {
                    format!(" ({absorbed} absorbed by temporary HP)")
                } else {
                    String::new()
                };
                format!("{amount} damage applied{taken_by_temp}; {remaining} HP remains.")
            }
            Command::Heal(_, amount) => {
                let remaining = p.heal(amount)?;
                format!("{amount} healing applied; {remaining} HP remains.")
            }
            Command::Initiative(_, total) => {
                // In combat, a total can be set or corrected, and never taken away.
                if state.phase != Phase::Setup && total.is_none() {
                    return Err("Enter an initiative total.".into());
                }
                p.initiative = total;
                p.shared_roll = None;
                let change = format!("Initiative set to {}.", display(total));
                if state.phase == Phase::Running {
                    let label = format!("{}: {change}", p.shown_name());
                    let at = state.order.iter().position(|i| *i == index);
                    // The current row keeps its place until its turn ends. Another row moves
                    // only when its total puts it somewhere else, so a tie keeps its order.
                    if at.is_some_and(|at| {
                        at != state.cursor && !State::in_place(state, at, roster_ties, waiting)
                    }) {
                        State::take_place_in_order(state, index, roster_ties, waiting);
                    }
                    return Ok(label);
                }
                change
            }
            Command::Bonus(_, bonus) => {
                if state.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                p.initiative_bonus = bonus;
                format!("Initiative bonus set to {}.", display(bonus))
            }
            Command::RollInitiative(_) => {
                if state.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                let bonus = p
                    .initiative_bonus
                    .ok_or("Set an initiative bonus or enter a total.")?;
                let (die, total) = roll_initiative(&mut state.random, bonus, p.initiative_mode)?;
                p.initiative = Some(total);
                p.shared_roll = None;
                format!("Initiative: {die} + {bonus} = {total}.")
            }
            Command::Presence(_, present) => {
                p.present = present;
                // An absent row may have begun with neither. Its HP comes first, in Correct
                // (the fight's rule refuses an arrival without it); a missing roll waits.
                let running = state.phase != Phase::Setup;
                if present && running && p.initiative.is_none() {
                    "Marked present with no initiative: last in the order until you set it.".into()
                } else if present {
                    "Marked present; retains initiative and state.".into()
                } else {
                    "Marked absent; retains initiative and state.".into()
                }
            }
            Command::Condition(..) => {
                let condition = typed.ok_or("Enter a condition name.")?;
                if condition.name().is_empty() {
                    return Err("Enter a condition name.".into());
                }
                // Only an entry that is its name is found by name: a counter the stat block
                // made stays beside a timer the DM types with its name (`Identity`).
                match p.conditions.iter().position(|c| c.named(condition.name())) {
                    // Words already on the row change their time and add nothing. Exhaustion
                    // at another level is the same entry: its level changes, and its time
                    // stays unless the words give one.
                    Some(at) => {
                        let old = p.conditions[at].clone();
                        let level = old.name() != condition.name()
                            && old.name().to_lowercase().starts_with("exhaustion");
                        let name = if level { condition.name() } else { old.name() }.to_owned();
                        let timed = condition.is_effect();
                        let changed = if timed {
                            condition.renamed(name)
                        } else if level {
                            old.clone().renamed(name)
                        } else {
                            return Err("That condition is already recorded.".into());
                        };
                        let line = if timed {
                            format!("Effect changed: {}.", changed.words())
                        } else {
                            format!("Condition changed: {} → {}.", old.words(), changed.words())
                        };
                        p.conditions[at] = changed;
                        line
                    }
                    None => {
                        let line = format!("{} added: {}.", kind(&condition), condition.words());
                        p.conditions.push(condition);
                        line
                    }
                }
            }
            Command::RemoveCondition(_, i) => {
                if i >= p.conditions.len() {
                    return Err("Condition is missing.".into());
                }
                let removed = p.conditions.remove(i);
                format!("{} removed: {}.", kind(&removed), removed.words())
            }
            Command::Concentration(_, value) => {
                p.concentrate(if value { ConcMove::Mark } else { ConcMove::End });
                format!(
                    "Concentration {}.",
                    if value { "marked" } else { "cleared" }
                )
            }
            // A new spell ends the one before, and the saves owed for it.
            Command::Concentrate(_, spell) => match p.concentrate(ConcMove::Cast(&spell)) {
                Some(old) => format!("Concentration on {old} ends. Concentrating on {spell}."),
                None => format!("Concentrating on {spell}."),
            },
            Command::DeathSaves(_, successes, failures) => {
                if successes > 3 || failures > 3 {
                    return Err("Death save counts must be from zero to three.".into());
                }
                p.successes = successes;
                p.failures = failures;
                {
                    let count = |n, single, plural| {
                        if n == 0 {
                            format!("0 {plural}")
                        } else {
                            crate::design::count(n, single, plural)
                        }
                    };
                    format!(
                        "Death saves: {}, {}.",
                        count(usize::from(successes), "success", "successes"),
                        count(usize::from(failures), "failure", "failures")
                    )
                }
            }
            Command::Note(_, note) => {
                if note.trim().is_empty() {
                    return Err("Enter a note.".into());
                }
                Self::append_note(&mut p.notes, &note);
                format!("DM note: {}", note.trim())
            }
            _ => return Err("Invalid participant command.".into()),
        };
        let label = format!("{}: {change}", p.shown_name());
        if state.phase == Phase::Setup {
            State::sort_initiative(state, roster_ties);
        }
        Ok(label)
    }
    /// The Run page's Undo of the newest step: the header's and the ended view's Undo, `U`,
    /// Ctrl+Z and a footer result's Undo. An earlier refusal ends; a refusal of this one is said
    /// in the run's footer (`undo_refused`).
    pub fn undo(&mut self) {
        self.undo_refused = None;
        // An ending from the run file can belong to a fight played before another one, so the
        // app decides it by the Timeline.
        if self.undo_unends_saved() {
            self.page.wants_unend = Some(Unend::Undo);
            return;
        }
        self.undo_said();
    }
    /// The run's one Undo of its newest step, its refusal kept for the run's footer.
    fn undo_said(&mut self) {
        if let Err(refusal) = self.travel(Travel::Undo) {
            self.undo_refused = Some(refusal);
        }
    }
    /// The run's Redo: the header's Redo and Ctrl+Shift+Z. A refusal is said in the run's
    /// footer, as Undo's is (`undo_refused`).
    pub fn redo(&mut self) {
        self.undo_refused = None;
        if let Err(refusal) = self.travel(Travel::Redo) {
            self.undo_refused = Some(refusal);
        }
    }
    /// The one move through the run's steps (#1020, #1089), whoever asks: Undo takes the
    /// newest step back, Redo puts back the step Undo took last, with the exact state and dice
    /// it left. The run file first (`on_disk_first`): it must still hold the bytes the run last
    /// wrote or read; then the file as the move leaves it is written whole (`moved_file`), and
    /// only then does the step leave or join the roster (`travelled`). A file that changed on
    /// disk, a folder that is gone or a write the system refused gives a refusal, and nothing
    /// changes: the roster, the steps and the file stay as they were. A run with no file only
    /// moves in memory.
    pub fn travel(&mut self, to: Travel) -> Result<(), crate::design::results::Refusal> {
        use crate::design::results::{FailedAct, Fallback, Name};
        let name = |words: &str| Name::new(words).unwrap_or(Name::fallback(Fallback::ThisFight));
        let act = match to {
            Travel::Undo => match self.last_step() {
                None => return Ok(()),
                Some(label) if label == END_STEP => FailedAct::EndingNotUndone {
                    fight: name(self.name.as_str()),
                },
                Some(label) => FailedAct::NotUndone { act: name(label) },
            },
            Travel::Redo => match self.redo_step() {
                None => return Ok(()),
                Some(step) => FailedAct::NotRedone {
                    act: name(step.label.as_str()),
                },
            },
        };
        self.on_disk_first(
            act,
            (),
            |run, campaign, ()| run.moved_file(campaign, to),
            |run, ()| run.travelled(to),
        )
        .map(|_| ())
    }
    /// The run file as a move leaves it (`travel`). Exact bytes (`Before::Exact`: an Undo's
    /// from before the step, a Redo's from while the file held it) go back as they are, so
    /// words that Splat did not write come back. Otherwise (`Before::Rebuilt`) the run as the
    /// move leaves it is serialized: the Undo stack without the step, with the step its push
    /// dropped at the limit back as the oldest, as `take_back` leaves it.
    fn moved_file(&self, campaign: Uuid, to: Travel) -> Result<Bytes, String> {
        let exact = match to {
            Travel::Undo => self
                .fight
                .history
                .last()
                .and_then(|step| step.file.before.exact()),
            Travel::Redo => self
                .redo_step()
                .ok_or("The fight has no step to redo.")?
                .file
                .exact(),
        };
        if let Some(bytes) = exact {
            return Ok(Bytes::Kept(bytes.clone()));
        }
        let form = match to {
            Travel::Undo => {
                let after = self.taken_back().ok_or("The fight has no step to undo.")?;
                let (newest, older) = self
                    .fight
                    .history
                    .split_last()
                    .ok_or("The fight has no step to undo.")?;
                let steps: Vec<_> = newest
                    .file
                    .displaced
                    .as_deref()
                    .map(|displaced| &displaced.step)
                    .into_iter()
                    .chain(older)
                    .map(UndoStep::kept)
                    .collect();
                self.saved_form_of(campaign, &after, &steps)?
            }
            Travel::Redo => {
                let step = self.redo_step().ok_or("The fight has no step to redo.")?;
                let (before, after) = self.redone(step);
                self.with_newest(campaign, &after, before, &step.label, step.from_sheet)?
            }
        };
        file_bytes(Ok(form)).map(Bytes::New)
    }
    /// Redo keeps the last sheet confirmation, as Undo does (`taken_back`).
    fn redone(&self, step: &Undone) -> (State, State) {
        let before = self.fight.state.clone();
        let mut after = step.after.clone();
        for (p, now) in after
            .participants
            .iter_mut()
            .zip(&self.fight.state.participants)
        {
            p.combat_values = now.combat_values.clone();
        }
        (before, after)
    }
    /// The step Redo puts back, while the run is as the last Undo or Redo left it.
    pub fn redo_step(&self) -> Option<&Undone> {
        match &self.fight.redo {
            Redo::Ready { steps, at } if *at == self.travel_mark() => steps.last(),
            _ => None,
        }
    }
    /// Redo's name, `Redo: 7 damage to Cinder Wolf`, while there is a step to put back.
    pub fn redo_label(&self) -> Option<String> {
        self.redo_step()
            .map(|step| format!("Redo: {}", step_name(&step.label)))
    }
    /// The run as a move leaves it: its step count and its Log's length (`Redo::Ready`).
    fn travel_mark(&self) -> (u64, usize) {
        (*self.fight.revision, self.fight.state.log.len())
    }
    /// The one move of the Undo steps and Redo together, once the run file holds it.
    fn travelled(&mut self, to: Travel) {
        let mark = self.travel_mark();
        let mut steps = match std::mem::take(&mut self.fight.redo) {
            Redo::Ready { steps, at } if at == mark => steps,
            _ => Vec::new(),
        };
        match to {
            Travel::Undo => {
                let Some(newest) = self.fight.history.last() else {
                    return;
                };
                // An ending and a planned group's add also changed another file: no Redo, also
                // after a save ended the add's ticket.
                let other_file =
                    newest.label == END_STEP || self.fight.plan_steps.contains(&newest.id);
                let undone = Undone {
                    after: self.fight.state.clone(),
                    label: newest.label.clone(),
                    target: newest.target.clone(),
                    from_sheet: newest.from_sheet,
                    id: newest.id,
                    // The file still holds the step (the move writes after this), and holds the
                    // run whole while no change waits to be saved.
                    file: match self.fight.storage.as_ref().and_then(Storage::baseline) {
                        Some(bytes) if !self.fight.dirty => Before::Exact(bytes.clone()),
                        _ => Before::Rebuilt(Rebuilt::NotOnDisk),
                    },
                };
                self.take_back();
                if other_file {
                    steps.clear();
                } else {
                    steps.push(undone);
                }
            }
            Travel::Redo => {
                let Some(step) = steps.pop() else {
                    return;
                };
                let (before, after) = self.redone(&step);
                let entering = before.phase != Phase::Running && after.phase == Phase::Running;
                self.fight.state = after;
                self.undo_refused = None;
                let id = self
                    .fight
                    .push_step(before, (step.label, step.target), step.from_sheet);
                self.fight.dm_steps += 1;
                self.move_offer(rolling::OfferMove::Step);
                self.forget_removed_participants();
                // The step's save is done again: its tile disarms, as after the first time.
                if let Some(cast) = self.casts.remove(&step.id) {
                    self.casts.insert(id, cast);
                    self.end_cast();
                }
                if entering || self.newest_is_next_turn() {
                    self.follow_turn();
                }
                self.notice = None;
                self.fight.dirty = true;
                self.error = None;
                self.fight.last_initiative = None;
            }
        }
        if !steps.is_empty() {
            self.fight.redo = Redo::Ready {
                steps,
                at: self.travel_mark(),
            };
        }
        self.prune_casts();
        self.fight.bound_files(UNDO_MEMORY_BYTES);
    }
}

impl Fight {
    /// The run file bytes kept for Undo and Redo (`UndoStep::file`, `Undone::file`) stay within
    /// `cap`, each copy counted once: the newest steps keep theirs (and the step each put
    /// back), then the steps Redo holds. Past the cap the older ones become
    /// `Rebuilt::Memory`, and their move writes the run serialized.
    fn bound_files(&mut self, cap: usize) {
        let mut seen = Vec::new();
        let mut total = 0usize;
        let mut bound = |before: &mut Before| {
            if let Before::Exact(bytes) = before {
                if !seen.contains(&bytes.id()) {
                    seen.push(bytes.id());
                    total = total.saturating_add(bytes.len());
                }
                if total > cap {
                    before.rebuild(Rebuilt::Memory);
                }
            }
        };
        for file in self.history.iter_mut().rev().map(|step| &mut step.file) {
            bound(&mut file.before);
            if let Some(displaced) = file.displaced.as_mut() {
                bound(&mut displaced.step.file.before);
            }
        }
        if let Redo::Ready { steps, .. } = &mut self.redo {
            for step in steps.iter_mut().rev() {
                bound(&mut step.file);
            }
        }
    }
}

impl Run {
    /// A change of the run that must be on disk before it shows (#1020, #1021 review): every
    /// Undo or Redo of a step (`travel`) and a group arrival (`execute`). `bytes` gives the run file as it holds the change (from `staged`,
    /// the change worked out, and the run's campaign); the one run-file write puts them on disk
    /// while the file holds the bytes the run last wrote or read; only then does `publish` make
    /// the change the run's, in memory, and the baseline moves to the written bytes. A file that
    /// changed on disk (or one that could not go back, whose files the run's line names), a
    /// folder that is gone or a write the system refused gives a refusal of `act`, and nothing
    /// of the run changes. A write on disk whose folder the system did not confirm publishes,
    /// and the run's line says so. A run with no file publishes at once. It gives the bytes
    /// written, if any.
    fn on_disk_first<S>(
        &mut self,
        act: crate::design::results::FailedAct,
        staged: S,
        bytes: impl FnOnce(&Self, Uuid, &S) -> Result<Bytes, String>,
        publish: impl FnOnce(&mut Self, S),
    ) -> Result<Option<FileBytes>, crate::design::results::Refusal> {
        use crate::design::results::{Cause, File, Folder, Recovery, Refusal, Step};
        let Some(campaign) = self.fight.storage.as_ref().map(|storage| storage.campaign) else {
            publish(self, staged);
            return Ok(None);
        };
        let written = bytes(self, campaign, &staged)
            .map_err(WriteFault::Failed)
            .and_then(|bytes| {
                let unsynced = self.fight.write_run_file(&bytes)?;
                Ok((bytes, unsynced))
            });
        let (bytes, unsynced) = match written {
            Ok(written) => written,
            Err(fault) => {
                let (cause, recovery) = match fault {
                    WriteFault::Changed => (Cause::Changed(File::RunFile), Step::KeepRun),
                    // The run's line names both files; the run meets the file as it is now.
                    WriteFault::NotRestored(words) => {
                        self.error = Some(words);
                        (Cause::Changed(File::RunFile), Step::KeepRun)
                    }
                    WriteFault::FolderGone => (
                        Cause::FolderGone(Folder::Runs),
                        Step::PutFolderBack(Folder::Runs),
                    ),
                    WriteFault::Failed(_) => (
                        Cause::NotChanged(File::RunFile),
                        Step::FixOutside(Folder::Runs),
                    ),
                };
                return Err(Refusal::new(act, cause, Recovery::First(recovery)));
            }
        };
        let kept = matches!(bytes, Bytes::Kept(_));
        publish(self, staged);
        self.baseline_moved(Some(bytes));
        let written = self
            .fight
            .storage
            .as_ref()
            .and_then(Storage::baseline)
            .cloned()
            .expect("the write moved the baseline");
        // Exact bytes hold the run as it was when they were kept, with nothing waiting to be
        // saved (`Before`), and the move made it that run again. New bytes are saved only when
        // the run in memory is what they hold.
        self.fight.dirty = !(kept || self.is_held_in(&written));
        // On disk, but the folder was not confirmed: the run's own line says so, as after a
        // save.
        if unsynced.is_some() {
            self.error = unsynced;
        }
        Ok(Some(written))
    }
    /// Undo keeps the last sheet confirmation, both in the file and on the roster.
    fn taken_back(&self) -> Option<State> {
        let mut previous = self.fight.history.last()?.before.clone();
        // What D&D Beyond last confirmed is a fact, not a step that can be taken back.
        for (p, now) in previous
            .participants
            .iter_mut()
            .zip(&self.fight.state.participants)
        {
            p.combat_values = now.combat_values.clone();
        }
        Some(previous)
    }
    /// The newest step leaves the run in memory, with no look at the run file, and the step
    /// its push dropped at the limit comes back. Only the one Undo (`travelled`) and the merge
    /// of typed initiative digits into one step call it. It gives the step's bytes from
    /// before it, which a merged step keeps.
    fn take_back(&mut self) -> Option<Before> {
        let state = self.taken_back()?;
        let step = self.fight.history.pop()?;
        {
            self.fight.count_step();
            self.fight.saved_steps = self.fight.saved_steps.min(self.fight.history.len());
            self.notice = None;
            self.fight.dm_steps += 1;
            self.move_offer(rolling::OfferMove::Step);
            self.fight.end_step_result(step.id);
            if self.ended() && state.phase == Phase::Running {
                self.page.panel = Panel::Reference;
            }
            self.fight.state = state;
            self.forget_removed_participants();
            // Undo of a save's damage step arms the save again, as it stood.
            if let Some(cast) = self.casts.get(&step.id).cloned() {
                self.resume_cast(cast);
            }
            self.fight.dirty = true;
            self.error = None;
            self.fight.last_initiative = None;
        }
        if let Some(displaced) = step.file.displaced {
            self.fight.restore_displaced(*displaced);
        }
        Some(step.file.before)
    }
    /// Undo can take away an encounter group, and these all hold a participant's place.
    fn forget_removed_participants(&mut self) {
        let count = self.fight.state.participants.len();
        // A draft belongs to its participant: one that left the run takes its words along.
        let keys: BTreeSet<&str> = self
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.key.as_str())
            .collect();
        self.effect_fields
            .retain(|key, _| keys.contains(key.as_str()));
        self.heal_fields
            .retain(|key, _| keys.contains(key.as_str()));
        self.tag_fields.retain(|key, _| keys.contains(key.as_str()));
        self.note_fields
            .retain(|key, _| keys.contains(key.as_str()));
        if self
            .page
            .effect_open
            .as_deref()
            .is_some_and(|key| !keys.contains(key))
        {
            self.page.effect_open = None;
        }
        self.fight.syncs.retain(|index, _| *index < count);
        self.fight.sync_shadows.retain(|index, _| *index < count);
        self.setup_inputs.retain(|index, _| *index < count);
        for totals in [&mut self.inline_totals, &mut self.correct_totals] {
            totals.retain(|key, _| keys.contains(key.as_str()));
        }
        self.page.live_initiative = self.page.live_initiative.filter(|edit| edit.row < count);
        for place in [&mut self.sheet_for, &mut self.page.focus_field] {
            *place = place.filter(|index| *index < count);
        }
        self.forget_removed_rollers();
    }
    /// The rules a single NPC roll can use. Initiative groups need a group to be different
    /// from individual rolls.
    pub fn roll_choices(&self) -> Vec<Grouping> {
        let has_group = self
            .fight
            .state
            .participants
            .iter()
            .any(|p| p.npc && p.initiative_group.is_some());
        Grouping::ALL
            .into_iter()
            .filter(|mode| *mode != Grouping::Explicit || has_group)
            .collect()
    }
}

impl Fight {
    /// The words a named Undo uses for this command, and the words in them that name what it
    /// acted on: the row that `name` gave at the label's start or end, or the one loot table.
    fn describe_named(&self, command: &Command) -> Named {
        let named = std::cell::RefCell::new(None);
        let label = self.describe_with(command, &|index| {
            let name = self
                .state
                .participants
                .get(*index)
                .map_or("a participant", |p| p.name.as_str());
            *named.borrow_mut() = Some(name.to_owned());
            name
        });
        let target = match command {
            Command::Loot(rolls) if rolls.len() == 1 => Some(rolls[0].roll.key.clone()),
            _ => named.into_inner(),
        }
        // Review of PR 338: a name between the act's words (`mark Ember Cultist absent`,
        // `move Oren Thistlewick up`) is a target too, shortened in its place.
        .filter(|name| {
            label.ends_with(name.as_str())
                || label.starts_with(name.as_str())
                || label.contains(&format!(" {name} "))
        });
        (label, target)
    }
    fn describe_with<'a>(&'a self, command: &Command, name: &dyn Fn(&usize) -> &'a str) -> String {
        let condition = |index: &usize, at: &usize| {
            self.state
                .participants
                .get(*index)
                .and_then(|p| p.conditions.get(*at))
        };
        match command {
            Command::RollNpcs(_) => "NPC initiative roll".into(),
            Command::Npc(i, _) => format!("NPC control on {}", name(i)),
            Command::RollMode(i, _) => format!("roll mode on {}", name(i)),
            Command::InitiativeBy(i, by) => {
                format!(
                    "initiative by {} for {}",
                    start::initiative_word(*by),
                    name(i)
                )
            }
            Command::HpBy(i, by) => format!("{} HP for {}", start::hp_word(*by), name(i)),
            Command::Tag(i, _) => format!("tag on {}", name(i)),
            Command::Begin => "start round 1".into(),
            Command::Next => NEXT_STEP.into(),
            // FJ5: the row and its direction, as Undo names every other step's act.
            Command::Move(from, to) => {
                let row = self.state.order.get(*from).copied().unwrap_or_default();
                format!(
                    "move {} {}",
                    name(&row),
                    if to < from { "up" } else { "down" }
                )
            }
            Command::MoveArrivalBefore(first, before) => {
                let target = Run::roll_block_name(&self.state, &self.state.participants[*before]);
                format!(
                    "move {} before {target}",
                    Run::arrival_name(&self.state, *first, &target)
                )
            }
            Command::End(_) => END_STEP.into(),
            Command::Continue => CONTINUE_STEP.into(),
            Command::Health(i, ..) => format!("HP correction on {}", name(i)),
            Command::TempHp(i, amount) => format!("{amount} temporary HP on {}", name(i)),
            Command::Damage(i, amount) => format!("{amount} damage to {}", name(i)),
            Command::Heal(i, amount) => format!("{amount} healing to {}", name(i)),
            Command::Initiative(i, _) | Command::RollInitiative(i) => {
                format!("initiative for {}", name(i))
            }
            Command::Bonus(i, _) => format!("initiative bonus on {}", name(i)),
            // FK6: the act first, then the row.
            Command::Presence(i, present) => format!(
                "mark {} {}",
                name(i),
                if *present { "present" } else { "absent" }
            ),
            Command::Condition(i, typed) => {
                let read = Condition::read(typed);
                let old = self
                    .state
                    .participants
                    .get(*i)
                    .and_then(|p| p.conditions.iter().find(|c| c.named(read.name())));
                match (read, old) {
                    (Condition::Label(words), Some(old))
                        if old.name() != words && words.starts_with("Exhaustion") =>
                    {
                        format!(
                            "exhaustion {} → {} on {}",
                            view::exhaustion_level(old.name()),
                            view::exhaustion_level(&words),
                            name(i)
                        )
                    }
                    (Condition::Effect(effect), _) => {
                        format!("add effect {} on {}", effect.name, name(i))
                    }
                    // FK11 (iter-29 G22, `docs/design-system.md:1576`): words that are not an
                    // official condition are an effect of the OTHER EFFECTS list, timed or
                    // not, so their Undo has the one form `add effect <words>`.
                    (Condition::Label(words), _)
                        if recognized_condition(&words).is_none()
                            && !words.starts_with("Exhaustion") =>
                    {
                        format!("add effect {words} on {}", name(i))
                    }
                    (Condition::Label(words), _) => format!("add {words} on {}", name(i)),
                }
            }
            Command::RemoveCondition(i, at) => match condition(i, at) {
                Some(old) if old.name().starts_with("Exhaustion") => format!(
                    "exhaustion {} → 0 on {}",
                    view::exhaustion_level(old.name()),
                    name(i)
                ),
                Some(old) if old.is_effect() => format!("remove {} from {}", old.name(), name(i)),
                old => format!(
                    "remove {} from {}",
                    old.map_or("an effect", Condition::name),
                    name(i)
                ),
            },
            Command::Spend(i, at) => format!(
                "spend {} on {}",
                condition(i, at).map_or("a use", Condition::name),
                name(i)
            ),
            Command::Refill(i, at) => format!(
                "refill {} on {}",
                condition(i, at).map_or("an effect", Condition::name),
                name(i)
            ),
            Command::Recharge(i, at) => match condition(i, at).and_then(Condition::time) {
                Some(effect::Time::Recharge { spent: false, .. }) => format!(
                    "{} spent",
                    condition(i, at).map_or("an effect", Condition::name)
                ),
                _ => format!("recharge roll for {}", name(i)),
            },
            Command::Concentration(i, value) => format!(
                "{} concentration for {}",
                if *value { "start" } else { "stop" },
                name(i)
            ),
            Command::Concentrate(i, spell) => format!("concentration on {spell} for {}", name(i)),
            Command::ConcSave(i, made) => format!(
                "concentration save {} for {}",
                if *made { "made" } else { "failed" },
                name(i)
            ),
            // FJ5: which save the step added, success or failure.
            Command::DeathSaves(i, successes, failures) => {
                let before = self.state.participants.get(*i);
                let (had_s, had_f) = before.map_or((0, 0), |p| (p.successes, p.failures));
                match (*successes > had_s, *failures > had_f) {
                    (true, false) => format!("add death save success on {}", name(i)),
                    (false, true) => format!("add death save failure on {}", name(i)),
                    _ => format!("change death saves on {}", name(i)),
                }
            }
            Command::Note(i, _) => format!("note on {}", name(i)),
            Command::AddGroup(group, _) | Command::MemberJoins(group, ..) => {
                format!("add {}", group.name)
            }
            // Every row it adds is named: `add 2 × Wolf`, as its button said.
            Command::AddCreature(group, _) => {
                let count: u64 = group.members.iter().map(|member| member.count).sum();
                if count > 1 {
                    format!("add {count} × {}", group.name)
                } else {
                    format!("add {}", group.name)
                }
            }
            Command::FromSheets(_) => "HP from the sheets".to_owned(),
            Command::Several(commands) => {
                let word = match commands.first() {
                    Some(Command::Health(_, hp, _)) => format!("HP set to {} on", display(*hp)),
                    Some(Command::RemoveCondition(i, at)) => {
                        let old = self
                            .state
                            .participants
                            .get(*i)
                            .and_then(|p| p.conditions.get(*at));
                        if let Some(old) = old.filter(|old| old.name().starts_with("Exhaustion")) {
                            let old = view::exhaustion_level(old.name());
                            let new = commands
                                .iter()
                                .find_map(|command| match command {
                                    Command::Condition(target, condition)
                                        if target == i && condition.starts_with("Exhaustion") =>
                                    {
                                        Some(view::exhaustion_level(condition))
                                    }
                                    _ => None,
                                })
                                .unwrap_or(0);
                            return format!("exhaustion {old} → {new} on {}", name(i));
                        }
                        "a change to".to_owned()
                    }
                    Some(Command::Heal(_, amount)) => format!("{amount} healing to"),
                    Some(Command::TempHp(_, amount)) => format!("{amount} temporary HP on"),
                    Some(Command::Damage(_, amount)) => {
                        // The largest amount, so a half does not misname the step.
                        let most = commands
                            .iter()
                            .filter_map(|command| match command {
                                Command::Damage(_, amount) => Some(*amount),
                                _ => None,
                            })
                            .max()
                            .unwrap_or(*amount);
                        format!("{most} damage to")
                    }
                    _ => "a change to".to_owned(),
                };
                let halves = commands
                    .iter()
                    .filter_map(|command| match command {
                        Command::Damage(_, amount) => Some(*amount),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let most = halves.iter().copied().max().unwrap_or(0);
                let half = halves.iter().filter(|amount| **amount < most).count();
                let saved = if half > 0 {
                    format!("{HALF_FOR}{half}")
                } else {
                    String::new()
                };
                format!("{word} {}{SEVERAL_TARGETS}{saved}", commands.len())
            }
            Command::TableRoll(roll) => format!("roll {}", roll.dice),
            // Short, because the ended view's header holds it beside the title.
            Command::Loot(rolls) => loot::describe(rolls),
        }
    }
}

impl Run {
    /// True when a sheet made the newest Undo step.
    fn undo_from_sheet(&self) -> bool {
        self.fight
            .history
            .last()
            .is_some_and(|step| step.from_sheet)
    }
    /// The words of the newest step's label that name what it acted on (`describe_named`).
    fn undo_target(&self) -> Option<&str> {
        self.fight.history.last()?.target.as_deref()
    }
    pub fn undo_label(&self) -> String {
        self.last_step().map_or_else(
            || "Undo".to_owned(),
            |label| format!("Undo: {}", step_name(label)),
        )
    }
    pub fn next_up(&self) -> Option<usize> {
        if self.fight.state.phase != Phase::Running {
            return None;
        }
        let count = self.fight.state.order.len();
        (1..=count)
            .map(|step| self.fight.state.order[(self.fight.state.cursor + step) % count])
            .find(|index| self.fight.state.participants[*index].present)
            .filter(|index| Some(*index) != self.current())
    }
    pub fn linked_participants(&self) -> Vec<usize> {
        self.fight
            .state
            .participants
            .iter()
            .enumerate()
            .filter(|(_, p)| remote_identity(p).is_some())
            .map(|(index, _)| index)
            .collect()
    }
    pub fn autosave(&mut self) {
        if self.fight.dirty
            && self.fight.storage.is_some()
            && !self.fight.disk_conflict
            && let Err(e) = self.save()
        {
            self.error = Some(e);
        }
    }
    /// The first participant whose sync is in this state.
    pub fn first_sync_in(&self, state: crate::combat_sync::SyncState) -> Option<usize> {
        self.fight
            .syncs
            .iter()
            .find(|(_, sync)| sync.state() == state)
            .map(|(index, _)| *index)
    }
    pub fn strip(&self) -> Strip {
        use crate::combat_sync::SyncState;
        // The shown name, with its tag: the header and the DM screen's run tile read it.
        let name = |index: usize| self.fight.state.participants[index].shown_name();
        Strip {
            round: self.fight.state.round,
            current: self.current().map(name),
            next: self.next_up().map(name),
            conflict: self.first_sync_in(SyncState::Conflict).map(name),
            sync_stopped: self
                .fight
                .syncs
                .values()
                .any(crate::combat_sync::CombatSync::session_lost),
            unsent: self.stranded_names(),
            sync_error: self.first_sync_in(SyncState::Error).map(name),
            not_saved: self.fight.disk_conflict || (self.fight.dirty && self.error.is_some()),
            running: self.fight.state.phase == Phase::Running,
            name: self.name.clone(),
        }
    }
    /// Each player in this fight as they are now, by the character's identity.
    pub fn party_now(&self) -> BTreeMap<Uuid, FightRow> {
        self.fight
            .state
            .participants
            .iter()
            .filter(|p| is_player(p))
            .map(|p| (p.definition.id, FightRow::from(p)))
            .collect()
    }
    /// Words for the notice line about the act the DM just took, from outside the run. The
    /// next run action clears them, as it clears every notice.
    pub fn tell(&mut self, words: String) {
        self.notice = Some(words);
    }

    /// The run's id, and whether it is running (past Setup, not ended): what a kept result
    /// that names the fights keeping their saved HP reads of the open run
    /// (`Encounters::saved_runs_revision`). No string is copied.
    pub fn keeps_saved_hp(&self) -> (Uuid, bool) {
        (self.id, matches!(self.fight.state.phase, Phase::Running))
    }

    /// What the timeline records about this run.
    pub fn timeline_fact(&self) -> crate::timeline::RunFact {
        #[cfg(any(test, feature = "test-support"))]
        TIMELINE_FACTS.with(|made| made.set(made.get() + 1));
        crate::timeline::RunFact {
            id: self.id,
            copied_from: self.recovery.copied_from,
            name: self.name.clone(),
            round: self.fight.state.round,
            state: match &self.fight.state.phase {
                Phase::Setup => crate::timeline::RunState::Setup,
                Phase::Running => crate::timeline::RunState::Running,
                Phase::Ended { outcome } => crate::timeline::RunState::Ended(outcome.clone()),
            },
            steps: self.fight.dm_steps,
        }
    }
    /// Whether the newest Undo step is a Next turn, by the words the step was named with
    /// (`describe_named`): the run strip offers its Undo only then.
    pub fn newest_is_next_turn(&self) -> bool {
        self.last_step() == Some(NEXT_STEP)
    }

    /// Next turn from the strip, the header or the keyboard.
    pub fn next_turn(&mut self) {
        self.run_command(Command::Next);
    }
    /// Review this row's conflict, or the first one from a summary. Never take an attack
    /// or a typed amount along to the new selection, even if the row is already selected.
    pub fn review_conflict(&mut self, key: Option<&str>) -> Option<usize> {
        self.review_sync(key, crate::combat_sync::SyncState::Conflict)
    }

    pub fn review_error(&mut self) -> Option<usize> {
        self.review_sync(None, crate::combat_sync::SyncState::Error)
    }

    fn review_sync(
        &mut self,
        key: Option<&str>,
        state: crate::combat_sync::SyncState,
    ) -> Option<usize> {
        use crate::combat_sync::SyncState;
        let index = match key {
            Some(key) => self
                .fight
                .state
                .participants
                .iter()
                .position(|p| p.key == key)?,
            None => self.first_sync_in(state)?,
        };
        if self.sync_word(index) != Some(state) {
            return None;
        }
        // Ending an armed save returns to the caster. Select the player
        // whose conflict was requested after that move.
        self.disarm();
        self.select(index);
        self.dock.amount.clear();
        self.dock.saves.clear();
        self.dock.reroll = None;
        self.page.focus_amount = false;
        self.page.panel = if state == SyncState::Error {
            Panel::Record
        } else {
            Panel::Reference
        };
        self.page.scroll_to_selected = true;
        self.page.close_lookup = true;
        Some(index)
    }
    /// The character whose sheet the side panel wants, if its participant is linked: the
    /// selection, or the actor while an action is armed.
    pub fn wanted_sheet(&self) -> Option<String> {
        remote_identity(self.fight.state.participants.get(self.panel_row())?).map(|(_, id)| id)
    }
    /// A sheet the shell found for the panel's participant, or none.
    pub fn set_sheet(&mut self, record: Option<&splat::character::EntitySnapshot>) {
        let row = self.panel_row();
        let unchanged = self.sheet_for == Some(row)
            && self.sheet.as_deref().map(|r| &r.source.content_hash)
                == record.map(|r| &r.source.content_hash);
        if !unchanged {
            self.sheet = record.cloned().map(Arc::new);
            self.sheet_for = Some(row);
            if let Some(record) = record {
                self.note_sheet_inspiration(row, record.initial.inspiration);
            }
        }
    }
    pub fn sync_names(
        &self,
        wanted: impl Fn(&crate::combat_sync::CombatSync) -> bool,
    ) -> Vec<String> {
        self.fight
            .syncs
            .iter()
            .filter(|(_, sync)| wanted(sync))
            .filter_map(|(index, _)| self.fight.state.participants.get(*index))
            .map(|p| p.name.clone())
            .collect()
    }
    /// The names of characters with sync changes not yet confirmed.
    pub fn pending_sync_names(&self) -> Vec<String> {
        self.sync_names(crate::combat_sync::CombatSync::pending_work)
    }
    pub fn pending_sync(&self) -> bool {
        self.fight
            .syncs
            .values()
            .any(crate::combat_sync::CombatSync::pending_work)
    }
    /// How many participants have a conflict to settle.
    fn conflict_count(&self) -> usize {
        self.fight
            .syncs
            .values()
            .filter(|sync| sync.state() == crate::combat_sync::SyncState::Conflict)
            .count()
    }
    /// Whose unsent values a close would lose: those the run does not hold itself.
    pub fn unsent_only_here_names(&self) -> Vec<String> {
        self.sync_names(crate::combat_sync::CombatSync::unsent_only_here)
    }
    /// A run file cannot restore these edits. Give the same warning for quitting Splat,
    /// pausing the fight and closing a finished run.
    pub fn sync_loss(&self) -> Option<String> {
        let changes = self
            .fight
            .syncs
            .iter()
            .filter_map(|(index, sync)| {
                let groups = sync.unsent_group_names();
                let name = self.fight.state.participants.get(*index)?.shown_name();
                (!groups.is_empty()).then(|| format!("{name} ({})", groups.join(", ")))
            })
            .collect::<Vec<_>>();
        (!changes.is_empty()).then(|| {
            format!(
                "Closing loses unconfirmed changes for {}.",
                changes.join(", ")
            )
        })
    }
    /// Who has changes a lost session left unsent.
    pub fn stranded_names(&self) -> Vec<String> {
        self.sync_names(crate::combat_sync::CombatSync::stranded)
    }
    pub fn path(&self) -> Option<&Path> {
        self.fight
            .storage
            .as_ref()
            .map(|storage| storage.path.as_path())
    }
    /// The encounter asks for the party to stay synced, or the DM asked for it in this run.
    pub fn keep_party_synced(&mut self) {
        self.keep_party_synced = true;
        self.changed();
    }
    /// A linked player with no sync starts one, and one the lost connection stopped starts
    /// again. Each first read asks before it replaces a value the DM changed.
    fn start_party_sync(&mut self, linked: Option<&str>) {
        for index in self.linked_participants() {
            let in_campaign = remote_identity(&self.fight.state.participants[index])
                .is_some_and(|(campaign, _)| linked == Some(campaign.as_str()));
            if in_campaign
                && self
                    .fight
                    .syncs
                    .get(&index)
                    .is_none_or(|s| s.session_lost())
            {
                self.fight.syncs.entry(index).or_default().start();
            }
        }
    }
}
/// What a sheet's removal of this condition names: `Frightened, 7 rounds left`.
fn condition_removed(condition: &Condition) -> String {
    match condition.time() {
        Some(effect::Time::Rounds { left: 0, .. }) => format!("{}, time was up", condition.name()),
        Some(effect::Time::Rounds { left, .. }) => format!(
            "{}, {}",
            condition.name(),
            crate::design::count(left as usize, "round left", "rounds left")
        ),
        _ => condition.name().to_owned(),
    }
}

pub fn mode_label(mode: i8) -> &'static str {
    match mode {
        -1 => "Disadvantage / surprised",
        1 => "Advantage",
        _ => "Normal roll",
    }
}

/// How often an open run looks for portraits that have arrived.
const PORTRAIT_REREAD: Duration = Duration::from_secs(30);

fn remote_identity(p: &Participant) -> Option<(String, String)> {
    let external = p.definition.fields.get("splat_external")?;
    if external.get("provider").and_then(Value::as_str) != Some("dndbeyond") {
        return None;
    }
    Some((
        external.get("campaign_id")?.as_str()?.into(),
        external.get("character_id")?.as_str()?.into(),
    ))
}
/// The sheet groups a participant shows. A sheet has others, which the run only keeps.
#[derive(Clone, Copy, PartialEq)]
enum SheetGroup {
    Hp,
    Death,
    Conditions,
}
impl SheetGroup {
    /// Its name in the sheet's values, and so in a saved run.
    fn key(self) -> &'static str {
        match self {
            Self::Hp => "hp",
            Self::Death => "death",
            Self::Conditions => "conditions",
        }
    }
}
/// Show these sheet values on the participant.
fn apply_sheet_values(
    p: &mut Participant,
    values: &BTreeMap<String, serde_json::Value>,
    max_hp: Option<i64>,
) {
    if let Some(max) = max_hp
        && let Some(hp) = values.get(SheetGroup::Hp.key())
    {
        p.max_hp = Some(max);
        p.set_hp(Some(
            (max - hp["removedHitPoints"].as_i64().unwrap_or(0)).max(0),
        ));
        p.temporary_hp = hp["temporaryHitPoints"].as_i64().unwrap_or(0);
    }
    // The sheet's death saves count only at 0 HP. Above it they are stale (HP that rose from 0
    // started them over, `Participant::set_hp`), so the same update read twice gives the same
    // saves.
    if let Some(death) = values.get(SheetGroup::Death.key())
        && p.hp().is_none_or(|hp| hp == 0)
    {
        p.successes = death["successCount"].as_u64().unwrap_or(0).min(3) as u8;
        p.failures = death["failCount"].as_u64().unwrap_or(0).min(3) as u8;
    }
    if let Some(conditions) = values
        .get(SheetGroup::Conditions.key())
        .and_then(serde_json::Value::as_object)
    {
        // One entry holds a condition and its count: an official condition the sheet still
        // has keeps its count, one it removed goes with its count, and one it adds starts
        // with none.
        let mut official = Vec::new();
        p.conditions.retain(|c| {
            let known = recognized_condition(c.name()).is_some();
            if known {
                official.push(c.clone());
            }
            !known
        });
        for (id, name) in crate::combat_sync::CONDITIONS {
            if let Some(level) = conditions.get(&id.to_string()) {
                let words = if id == 4 {
                    format!("Exhaustion ({})", level.as_u64().unwrap_or(1))
                } else {
                    name.into()
                };
                // By what it is, whatever its level: Exhaustion at a new level keeps its time.
                let kept = official
                    .iter()
                    .position(|c| recognized_condition(c.name()).map(|(id, _)| id) == Some(id));
                p.conditions.push(match kept {
                    Some(at) => official.remove(at).renamed(words),
                    None => Condition::Label(words),
                });
            }
        }
    }
}

/// Which groups of these sheet values would change what this participant shows.
fn groups_that_differ(
    p: &Participant,
    values: &BTreeMap<String, serde_json::Value>,
    max_hp: Option<i64>,
) -> Vec<SheetGroup> {
    let mut shown = p.clone();
    apply_sheet_values(&mut shown, values, max_hp);
    shadow_differences(&SheetShadow::of(p), &SheetShadow::of(&shown))
}

/// What changed for this participant, from what to what.
fn change_line(
    name: &str,
    before: &SheetShadow,
    after: &SheetShadow,
    maximum: (Option<i64>, Option<i64>),
) -> String {
    let mut parts = Vec::new();
    if maximum.0 != maximum.1 {
        parts.push(format!(
            "maximum HP {} → {}",
            display(maximum.0),
            display(maximum.1)
        ));
    }
    if before.hp != after.hp {
        parts.push(format!("HP {} → {}", display(before.hp), display(after.hp)));
    }
    if before.temp != after.temp {
        parts.push(format!("temp HP {} → {}", before.temp, after.temp));
    }
    if (before.successes, before.failures) != (after.successes, after.failures) {
        parts.push(format!(
            "death saves {} and {} → {} and {}",
            before.successes, before.failures, after.successes, after.failures
        ));
    }
    let official = |shadow: &SheetShadow| -> Vec<Condition> {
        shadow
            .conditions
            .iter()
            .filter(|c| recognized_condition(c.name()).is_some())
            .cloned()
            .collect()
    };
    let same = |a: &Condition, b: &Condition| {
        recognized_condition(a.name()) == recognized_condition(b.name())
    };
    let (old, new) = (official(before), official(after));
    // A condition with a count says what went with it: `Frightened, 7 rounds left removed`.
    for gone in old.iter().filter(|c| !new.iter().any(|n| same(c, n))) {
        parts.push(format!("{} removed", condition_removed(gone)));
    }
    for added in new.iter().filter(|c| !old.iter().any(|o| same(c, o))) {
        parts.push(format!("{} added", added.name()));
    }
    format!("{name} {}", parts.join(", "))
}

/// Which groups hold different values in these two. Only conditions the sheet knows count, by
/// what they are: `poisoned` and `Poisoned` are one condition.
fn shadow_differences(now: &SheetShadow, then: &SheetShadow) -> Vec<SheetGroup> {
    let sorted = |conditions: &[Condition]| {
        let mut conditions: Vec<String> = conditions
            .iter()
            .filter_map(|c| recognized_condition(c.name()))
            .map(|(id, level)| format!("{id}:{level}"))
            .collect();
        conditions.sort();
        conditions
    };
    let mut groups = Vec::new();
    if (now.hp, now.temp) != (then.hp, then.temp) {
        groups.push(SheetGroup::Hp);
    }
    if (now.successes, now.failures) != (then.successes, then.failures) {
        groups.push(SheetGroup::Death);
    }
    if sorted(&now.conditions) != sorted(&then.conditions) {
        groups.push(SheetGroup::Conditions);
    }
    groups
}

/// This group as the sheet would hold the participant's values.
fn local_group(
    p: &Participant,
    group: SheetGroup,
    template: &serde_json::Value,
    max_hp: Option<i64>,
) -> Option<serde_json::Value> {
    match group {
        SheetGroup::Hp => Some(serde_json::json!({
            "removedHitPoints": (max_hp? - p.hp()?).max(0),
            "temporaryHitPoints": p.temporary_hp,
        })),
        SheetGroup::Death => Some(serde_json::json!({
            "successCount": p.successes,
            "failCount": p.failures,
        })),
        SheetGroup::Conditions => {
            let mut conditions = template.clone();
            let values = conditions.as_object_mut()?;
            for (id, _) in crate::combat_sync::CONDITIONS {
                values.remove(&id.to_string());
            }
            for condition in &p.conditions {
                if let Some((id, level)) = recognized_condition(condition.name()) {
                    values.insert(id.to_string(), level);
                }
            }
            Some(conditions)
        }
    }
}

/// A first read. A value the DM recorded is never replaced without their say: where the run
/// differs from the last value D&D Beyond confirmed, or from where it began if there is none,
/// and the sheet differs too, they choose with the usual conflict controls. With no change,
/// the sheet's values stand.
fn hold_local_changes(p: &mut Participant, sync: &mut crate::combat_sync::CombatSync) {
    let matched = sync.take_matched().filter(|matched| !matched.is_empty());
    let last_read = matched
        .clone()
        .or_else(|| Some(p.combat_values.clone()).filter(|values| !values.is_empty()));
    let changed = match (matched, &p.started) {
        (Some(matched), _) => groups_that_differ(p, &matched, p.max_hp),
        (None, Some(started)) if p.combat_values.is_empty() => {
            shadow_differences(&SheetShadow::of(p), started)
        }
        (None, Some(_)) => groups_that_differ(p, &p.combat_values, p.max_hp),
        // A save from before starting values were kept. Its match can hold unsent values, so
        // nothing there shows what the DM changed. Every difference asks, this once.
        (None, None) => vec![SheetGroup::Hp, SheetGroup::Death, SheetGroup::Conditions],
    };
    if p.started.is_none() {
        p.started = Some(SheetShadow::of(p));
    }
    let sheet = sync.values().clone();
    let max = sync.max_hp();
    for group in groups_that_differ(p, &sheet, max) {
        // Above the sheet's maximum, a value can only be the sheet's own: the notice says so.
        if changed.contains(&group)
            && let Some(local) = sheet
                .get(group.key())
                .and_then(|t| local_group(p, group, t, max))
                .filter(|local| sheet.get(group.key()) != Some(local))
        {
            // Only the run changed, and the sheet cannot be sent to: there is nothing to settle.
            let sheet_same = last_read
                .as_ref()
                .is_some_and(|read| read.get(group.key()) == sheet.get(group.key()));
            if sync.read_only() && sheet_same {
                sync.note_while_stopped(group.key(), local);
            } else {
                sync.hold_conflict(group.key(), local);
            }
        }
    }
}

fn recognized_condition(text: &str) -> Option<(u64, serde_json::Value)> {
    for (id, name) in crate::combat_sync::CONDITIONS {
        if text.eq_ignore_ascii_case(name) {
            return Some((
                id,
                if id == 4 {
                    1.into()
                } else {
                    serde_json::Value::Null
                },
            ));
        }
        if id == 4
            && let Some(level) = text
                .strip_prefix("Exhaustion (")
                .and_then(|s| s.strip_suffix(')'))
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| (1..=6).contains(n))
        {
            return Some((id, level.into()));
        }
    }
    None
}
impl Run {
    pub fn tick_sync(
        &mut self,
        ctx: &StateContext,
        session: Option<crate::auth::Session>,
        epoch: u64,
        linked: Option<&str>,
    ) {
        self.connected = session.is_some();
        if !self.connected {
            self.fight
                .syncs
                .values_mut()
                .for_each(crate::combat_sync::CombatSync::session_ended);
        }
        if self.stopping().is_some() {
            return;
        }
        let ended = self.ended();
        if ended {
            // Keep a failed request with its character until dismissed. Its
            // presence alone must not start another read or hold the run open.
            self.fight
                .syncs
                .retain(|_, sync| !sync.enabled || sync.pending_work() || sync.failed_action());
        } else if self.connected && self.keep_party_synced {
            self.start_party_sync(linked);
        }
        // Inspiration the run spent goes to each sheet that can take it now.
        self.settle_spent_inspiration();
        let mut changed_participants = Vec::new();
        let mut sheet_indices = Vec::new();
        let mut identities = std::collections::BTreeSet::new();
        let mut changes = Vec::new();
        let mut from_sheet = Vec::new();
        let mut from_panel = Vec::new();
        let mut choice_indices = Vec::new();
        for (index, sync) in &mut self.fight.syncs {
            if ended && sync.enabled && !sync.pending_work() {
                continue;
            }
            if sync.updated {
                self.notice = None;
            }
            let p = &mut self.fight.state.participants[*index];
            let Some((campaign, id)) = remote_identity(p) else {
                continue;
            };
            if linked != Some(campaign.as_str()) {
                sync.stop();
                sync.error = Some(
                    "Link this campaign to the character’s D&D Beyond campaign to sync.".into(),
                );
                continue;
            }
            if sync.enabled && !identities.insert(id.clone()) {
                sync.stop();
                sync.error = Some("Another participant is already syncing this character.".into());
                continue;
            }
            // Recorded while sync was stopped: these cannot go yet, and they count.
            if sync.stopped_after_read() {
                let values = sync.values().clone();
                let max = sync.max_hp();
                for group in groups_that_differ(p, &values, max) {
                    if let Some(local) = values
                        .get(group.key())
                        .and_then(|t| local_group(p, group, t, max))
                    {
                        sync.note_while_stopped(group.key(), local);
                    }
                }
            }
            let before = SheetShadow::of(p);
            if sync.ready()
                && let Some(shadow) = self.fight.sync_shadows.get(index)
            {
                if let Some(mut hp) = sync.values().get(SheetGroup::Hp.key()).cloned() {
                    if before.hp != shadow.hp
                        && let (Some(current), Some(max)) = (before.hp, sync.max_hp())
                    {
                        hp["removedHitPoints"] = (max - current).max(0).into();
                    }
                    if before.temp != shadow.temp {
                        hp["temporaryHitPoints"] = before.temp.into();
                    }
                    sync.set_group(SheetGroup::Hp.key(), hp);
                }
                if before.successes != shadow.successes || before.failures != shadow.failures {
                    sync.set_group(SheetGroup::Death.key(),serde_json::json!({"successCount":before.successes,"failCount":before.failures}));
                }
                // Only what the sheet knows: an effect's words and a count stay in the run.
                let group = SheetGroup::Conditions;
                if shadow_differences(&before, shadow).contains(&group)
                    && let Some(conditions) = sync
                        .values()
                        .get(group.key())
                        .and_then(|t| local_group(p, group, t, sync.max_hp()))
                {
                    sync.set_group(group.key(), conditions);
                }
            }
            sync.tick(ctx, session.clone(), epoch, &campaign, &id);
            let first_read = sync.take_first_read();
            if first_read {
                hold_local_changes(p, sync);
            }
            if sync.ready() {
                let participant_before = p.clone();
                let maximum_before = p.max_hp;
                apply_sheet_values(p, sync.values(), sync.max_hp());
                let after = SheetShadow::of(p);
                // Anything that reached the run here took no step of its own. Undo would put
                // the older value back and send it, so the steps before it end here.
                let changed =
                    !shadow_differences(&before, &after).is_empty() || maximum_before != p.max_hp;
                if changed {
                    changed_participants.push((*index, participant_before));
                    let line =
                        change_line(&p.shown_name(), &before, &after, (maximum_before, p.max_hp));
                    if !sync.chose_remote && (sync.updated || first_read) {
                        sheet_indices.push(*index);
                        from_sheet.push(line);
                    } else {
                        from_panel.push(line);
                        choice_indices.push(*index);
                    }
                }
                // Only what D&D Beyond has confirmed. Saving unsent values here would make
                // them look matched after a close, and the next read would replace them.
                let confirmed = sync.confirmed().cloned().unwrap_or_default();
                if changed || p.combat_values != confirmed {
                    p.combat_values = confirmed;
                    changes.push(p.name.clone());
                }
                self.fight.sync_shadows.insert(*index, after);
                sync.updated = false;
                sync.chose_remote = false;
            } else {
                self.fight.sync_shadows.remove(index);
            }
        }
        if !changes.is_empty() {
            // The sheet's values are in the run before any step they make: not on disk yet.
            self.changed();
            if !from_sheet.is_empty() || !from_panel.is_empty() {
                let mut before_sync = self.fight.state.clone();
                for (index, participant) in changed_participants {
                    before_sync.participants[index] = participant;
                }
                self.reconcile_sync_history(&before_sync, &sheet_indices, &choice_indices);
                self.note_sync_changes(&from_sheet, &from_panel);
            }
            if self.fight.storage.is_some()
                && let Err(e) = self.save()
            {
                self.error = Some(e);
            }
        }
    }
}
impl Run {
    fn participant_edit(participant: &Participant) -> serde_json::Value {
        let mut value = serde_json::to_value(participant).expect("a saved participant");
        // Read confirmations are facts, not changes made by the history step.
        if let Some(fields) = value.as_object_mut() {
            fields.remove("combat_values");
            fields.remove("started");
        }
        value
    }

    /// Snapshots include the whole run. Drop a step only if it changed this character,
    /// then carry the new sheet values through the snapshots that remain.
    fn reconcile_sync_history(&mut self, before: &State, indices: &[usize], choices: &[usize]) {
        // The sheet's values change the steps; Redo's states would put the old values back.
        self.fight.redo = Redo::None;
        self.prune_casts();
        // No file's bytes from before hold the sheet's values.
        self.fight.rebuild_all(Rebuilt::Changed);
        let mut dropped = Vec::new();
        // A multi-target step is atomic. If it also touched another participant, its
        // older steps cannot safely cross this boundary either. Say which steps were lost.
        let mut affected: BTreeSet<usize> = indices.iter().copied().collect();
        loop {
            let old = affected.len();
            for (at, previous) in self.fight.history.iter().enumerate() {
                let previous = &previous.before;
                let next = self
                    .fight
                    .history
                    .get(at + 1)
                    .map_or(before, |next| &next.before);
                let changed: Vec<_> = (0..next.participants.len().max(previous.participants.len()))
                    .filter(|index| {
                        match (
                            previous.participants.get(*index),
                            next.participants.get(*index),
                        ) {
                            (Some(a), Some(b)) => {
                                Self::participant_edit(a) != Self::participant_edit(b)
                            }
                            // A row that joins (or leaves) is a change of who is in the
                            // fight, not an edit of that row: a late arrival's sheet does not
                            // reach steps from before it was here.
                            _ => false,
                        }
                    })
                    .collect();
                if changed.iter().any(|index| affected.contains(index)) {
                    affected.extend(changed);
                }
            }
            if old == affected.len() {
                break;
            }
        }
        let indices: Vec<_> = affected.into_iter().collect();
        let mut saved = self.fight.saved_steps.min(self.fight.history.len());
        let touched: Vec<bool> = (0..self.fight.history.len())
            .map(|at| {
                let previous = &self.fight.history[at].before;
                let next = self
                    .fight
                    .history
                    .get(at + 1)
                    .map_or(before, |next| &next.before);
                indices.iter().any(|index| {
                    match (
                        previous.participants.get(*index),
                        next.participants.get(*index),
                    ) {
                        (Some(a), Some(b)) => {
                            Self::participant_edit(a) != Self::participant_edit(b)
                        }
                        // Not in this snapshot, or joined in this step: a membership change.
                        _ => false,
                    }
                })
            })
            .collect();
        // A step a dropped step had put back goes with it; the rest keep theirs (`Rebuilt`).
        for (at, (mut step, touches)) in std::mem::take(&mut self.fight.history)
            .into_iter()
            .zip(touched)
            .enumerate()
        {
            if touches {
                saved -= usize::from(at < self.fight.saved_steps);
                self.fight.step_results.owner_changed(&StepOwner {
                    run: self.fight.results_scope,
                    step: step.id,
                });
                dropped.push(step.label);
                continue;
            }
            // The sheet's values go only to the snapshots that hold the row.
            for index in &indices {
                if let Some(row) = step.before.participants.get_mut(*index) {
                    *row = self.fight.state.participants[*index].clone();
                }
            }
            self.fight.history.push(step);
        }
        self.fight.saved_steps = saved;
        self.removed_steps = dropped.len();
        if !dropped.is_empty() {
            let line = format!("Sheet update removed Undo steps: {}.", dropped.join("; "));
            self.fight.state.log.push(line.clone());
            for step in &mut self.fight.history {
                step.before.log.push(line.clone());
            }
        }
        if !choices.is_empty() {
            let mut previous = before.clone();
            for index in &indices {
                previous.participants[*index] = self.fight.state.participants[*index].clone();
            }
            let label = if let [index] = choices {
                let old = &before.participants[*index];
                let now = &self.fight.state.participants[*index];
                let what = if old.conditions == now.conditions
                    && old.successes == now.successes
                    && old.failures == now.failures
                {
                    "HP"
                } else {
                    "values"
                };
                format!("{SHEET_SOURCE}{what} for {}", now.name)
            } else {
                format!(
                    "{SHEET_SOURCE}values for {}",
                    crate::design::count(choices.len(), "character", "characters")
                )
            };
            // One character's step names that row; a count of characters names none.
            let target = match choices {
                [index] => Some(self.fight.state.participants[*index].name.clone()),
                _ => None,
            };
            self.fight.state.last_change = Some(Self::change_with_result(
                &self.fight.state,
                &label,
                target.as_deref(),
            ));
            self.keep_own_step(previous, (label, target), true);
        }
    }

    /// The log keeps the complete change; the notice names each character's undo boundary.
    fn note_sync_changes(&mut self, from_sheet: &[String], from_panel: &[String]) {
        let mut what = Vec::new();
        if !from_sheet.is_empty() {
            what.push(format!("From D&D Beyond: {}.", from_sheet.join("; ")));
        }
        if !from_panel.is_empty() {
            what.push(format!("In the sync panel: {}.", from_panel.join("; ")));
        }
        let what = what.join(" ");
        let mut changes: Vec<String> = Vec::new();
        for line in from_sheet {
            for (index, part) in line.split(", ").enumerate() {
                if index == 0
                    || self
                        .fight
                        .state
                        .participants
                        .iter()
                        .any(|p| part.starts_with(&p.name))
                {
                    changes.push(part.to_owned());
                } else if let Some(last) = changes.last_mut() {
                    last.push_str(", ");
                    last.push_str(part);
                }
            }
        }
        self.notice_changes = changes.len();
        // FJ1: the notice says when the update took Undo steps away, so the header's Undo
        // label does not change with no cause in view. The Log names each step.
        let removed = std::mem::take(&mut self.removed_steps);
        let removed = (removed > 0).then(|| {
            format!(
                " · {} removed",
                crate::design::count(removed, "Undo step", "Undo steps")
            )
        });
        self.notice_summary = changes.first().map(|first| {
            let more = self.notice_changes.saturating_sub(1);
            let first = self
                .fight
                .state
                .participants
                .iter()
                .find_map(|participant| {
                    first.strip_prefix(&participant.name).map(|rest| {
                        format!(
                            "{}{SHEET_CHANGED}{}",
                            participant.name,
                            rest.trim_start_matches(':')
                        )
                    })
                })
                .unwrap_or_else(|| first.clone());
            let summary = if more == 0 {
                first
            } else {
                format!(
                    "{first} and {}",
                    crate::design::count(more, "more sheet", "more sheets")
                )
            };
            format!("{summary}{}", removed.as_deref().unwrap_or(""))
        });
        self.fight.state.log.push(what.clone());
        for step in &mut self.fight.history {
            step.before.log.push(what.clone());
        }
        let names: Vec<_> = self
            .fight
            .state
            .participants
            .iter()
            .filter(|p| from_sheet.iter().any(|line| line.starts_with(&p.name)))
            .map(|p| format!("Undo for {} stops here", p.name))
            .collect();
        self.notice = (!from_sheet.is_empty()).then(|| {
            if names.is_empty() {
                what
            } else {
                format!("{what} {}.", names.join(". "))
            }
        });
        self.fight.undo_stopped = true;
        let names: Vec<_> = self
            .fight
            .state
            .participants
            .iter()
            .filter(|p| from_sheet.iter().any(|line| line.starts_with(&p.name)))
            .map(|p| p.name.as_str())
            .collect();
        self.fight.undo_boundary = Some(match names.as_slice() {
            [name] => format!("Nothing to undo since {name}’s sheet changed"),
            _ => "Nothing to undo since the sheets changed".to_owned(),
        });
    }
    /// A sheet changed outside Splat, with these words for what changed.
    #[cfg(any(test, feature = "test-support"))]
    pub fn note_sheet_update(&mut self, lines: &[String]) {
        let before = self.fight.state.clone();
        let indices: Vec<_> = self
            .fight
            .state
            .participants
            .iter()
            .enumerate()
            .filter(|(_, p)| lines.iter().any(|line| line.starts_with(&p.name)))
            .map(|(at, _)| at)
            .collect();
        self.reconcile_sync_history(&before, &indices, &[]);
        self.note_sync_changes(lines, &[]);
    }
}
type SavedRun = splat_campaign::encounter_run::SavedRun;
/// The step that joined a planned group from the DM screen, the group's name, and its run
/// file: its path and the bytes of the add's own first save. Its Undo is any step's
/// (`Run::moved_file`). Only `Run::baseline_moved` changes `saved` or ends the join for a
/// write of the file.
struct PlanJoin {
    step: u64,
    name: String,
    path: PathBuf,
    saved: Option<FileBytes>,
}

/// The next fight state, its Undo name and the changes to show after commit.
struct Staged {
    next: State,
    named: Named,
    recharged: Option<effect::RechargeRoll>,
    began: bool,
    follow_turn: bool,
    roster_ties: bool,
    live_initiative: Option<(usize, i64, bool, bool)>,
    initiative_edit: Option<usize>,
    /// What an arrival step is, for the Arrivals footer (`Run::arrival_steps`).
    arrival: Option<Arrival>,
    /// The file's bytes from before the step that this one merges into (typed initiative
    /// digits): the merged step keeps them.
    merged: Option<Before>,
}

/// An Undo step that Arrivals' footer reports: someone joined (a group, a creature added by
/// hand, a late party member), or a tied arrival moved. Each arrival command says it here, so
/// the footer never reads the log's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Creature,
    Joined,
    Moved,
}

/// Why the encounter tile's join of a planned group did not happen (`Run::join_from_plan`).
/// Nothing of the run changed.
#[derive(Debug)]
pub enum JoinRefused {
    /// The run file's write refused it: the file changed on disk, its folder is gone, or the
    /// system refused.
    Typed(crate::design::results::Refusal),
    /// The fight or the group refused the add, in the run's words (the fight has ended, the
    /// group has no members or no initiative).
    Words(String),
}

/// A run's file form as the bytes Splat writes.
fn file_bytes(saved: Result<SavedRun, String>) -> Result<Vec<u8>, String> {
    saved.and_then(|saved| serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string()))
}

/// Why a write of the run file did not happen (`Fight::write_run_file`).
enum WriteFault {
    /// The campaign's or the run's folder is gone.
    FolderGone,
    /// The file holds other bytes than the run last wrote or read.
    Changed,
    /// The system refused the read or the write, in its words.
    Failed(String),
    /// The file changed while Splat wrote it, and the other file could not go back: the words
    /// name both paths.
    NotRestored(String),
}

pub use storage::Storage;
use storage::{Bytes, FileBytes};

/// The run's file. Its baseline (the bytes the run last wrote or read) has one setter, so a
/// planned group's join sees every write of the file.
mod storage {
    use super::PlanJoin;
    use std::path::PathBuf;
    use std::sync::Arc;
    use uuid::Uuid;

    /// A run file's bytes, as a read or a write of it left them. Only `Storage` makes one, from
    /// the bytes it read or wrote, so an Undo or a Redo that writes one (`Run::moved_file`)
    /// puts back what the file held, never the run serialized again. A clone shares the
    /// bytes: each step that saw the same file holds the one copy.
    #[derive(Clone)]
    pub struct FileBytes(Arc<[u8]>);

    impl FileBytes {
        /// The one copy that clones share, for counting it once (`Run::bound_files`).
        pub fn id(&self) -> *const () {
            Arc::as_ptr(&self.0).cast()
        }
    }

    impl std::ops::Deref for FileBytes {
        type Target = [u8];
        fn deref(&self) -> &[u8] {
            &self.0
        }
    }

    /// What a write of the run file puts on disk: bytes a read or write left (`Kept`), or new
    /// bytes of the run serialized (`New`).
    pub enum Bytes {
        Kept(FileBytes),
        New(Vec<u8>),
    }

    impl std::ops::Deref for Bytes {
        type Target = [u8];
        fn deref(&self) -> &[u8] {
            match self {
                Self::Kept(kept) => kept,
                Self::New(bytes) => bytes,
            }
        }
    }

    pub struct Storage {
        pub(super) path: PathBuf,
        /// The run's file, held while the run is the window's (`Run::hold_file`): the run in
        /// memory is its truth, so its own saves are no news to the Encounters list, and the
        /// list reads the file again when the run lets it go (it closes, or saves to another
        /// file). A run read only to list it holds nothing.
        pub(super) hold: Option<splat_campaign::changes::Live>,
        pub(super) root: PathBuf,
        pub(super) campaign: Uuid,
        baseline: Option<FileBytes>,
    }

    impl Storage {
        pub(super) fn new(
            path: PathBuf,
            root: PathBuf,
            campaign: Uuid,
            baseline: Option<Vec<u8>>,
        ) -> Self {
            let baseline = baseline.map(|bytes| FileBytes(bytes.into()));
            Self {
                path,
                hold: None,
                root,
                campaign,
                baseline,
            }
        }

        /// The bytes the run last wrote or read.
        pub(super) fn baseline(&self) -> Option<&FileBytes> {
            self.baseline.as_ref()
        }

        /// The one way the baseline moves (each write and read of the file). New bytes become
        /// this file's; kept bytes stay the one copy. A planned group's `join` stays only while
        /// each write is of its file, with the bytes of the add's own save, and its step is the
        /// `newest`; any other write ends the join and its result line (a change of its files).
        /// No write can be taken for the add's save.
        pub(super) fn set_baseline(
            &mut self,
            bytes: Option<Bytes>,
            join: &mut Option<PlanJoin>,
            newest: Option<u64>,
        ) {
            let bytes = bytes.map(|bytes| match bytes {
                Bytes::Kept(kept) => kept,
                Bytes::New(bytes) => FileBytes(bytes.into()),
            });
            if join.as_ref().is_some_and(|open| {
                *self.path != *open.path
                    || newest != Some(open.step)
                    || open.saved.as_deref() != bytes.as_deref()
                    || open.saved.is_none()
            }) {
                *join = None;
            }
            self.baseline = bytes;
        }
    }
}

impl Run {
    pub fn refresh_portraits(&mut self) {
        if self
            .portraits_read
            .is_some_and(|read| read.elapsed() < PORTRAIT_REREAD)
        {
            return;
        }
        self.portraits_read = Some(Instant::now());
        let Some(campaign) = self.fight.storage.as_ref().map(|storage| storage.campaign) else {
            return;
        };
        let Ok(cache) = crate::hermetic::character_cache() else {
            return;
        };
        self.portraits = self
            .fight
            .state
            .participants
            .iter()
            .filter_map(remote_identity)
            .map(|(remote, id)| {
                let portrait = cache.find_portrait(campaign, &remote, &id);
                (id, portrait)
            })
            .collect();
    }
    /// The picture for a participant's row: a character's portrait, or a creature's art.
    pub fn row_art(&self, ctx: &StateContext, p: &Participant) -> Option<PathBuf> {
        match remote_identity(p) {
            Some((_, id)) => self.portraits.get(&id).cloned().flatten(),
            None => crate::art::entry_art(ctx, &p.definition),
        }
    }
    /// Shared run-state words for setup, live play and saved rows.
    pub fn state_words(&self, paused: bool) -> String {
        state_words(
            self.fight.state.round,
            paused,
            matches!(self.fight.state.phase, Phase::Ended { .. }),
        )
    }

    fn mark_closed(&mut self) {
        let Some(storage) = &self.fight.storage else {
            return;
        };
        let latest = storage
            .path
            .parent()
            .and_then(|parent| fs::read_dir(parent).ok())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|file| file.path().extension().is_some_and(|ext| ext == "json"))
            .filter_map(|file| read_saved(&file.path(), storage.campaign).ok())
            .map(|saved| saved.recovery.closed_order)
            .max()
            .unwrap_or(0);
        self.recovery.closed_order = latest.saturating_add(1);
        self.changed();
    }

    pub fn needs_save(&self) -> bool {
        self.fight.dirty
    }
    /// Say which encounter this run came from. Call it before the first save.
    pub fn came_from(&mut self, encounter: Uuid) {
        self.source = Some(encounter);
    }
    /// Damage and a condition on one participant, as the DM gives them in the run.
    #[cfg(test)]
    pub fn hurt_for_test(&mut self, index: usize, amount: i64, condition: &str) {
        self.apply(Command::Damage(index, amount)).unwrap();
        self.apply(Command::Condition(index, condition.into()))
            .unwrap();
    }
    /// One participant's HP and conditions.
    #[cfg(test)]
    pub fn combat_state_for_test(&self, index: usize) -> (Option<i64>, Vec<String>) {
        let participant = &self.fight.state.participants[index];
        let words = participant.conditions.iter().map(Condition::words);
        (participant.hp(), words.collect())
    }
    /// The encounter this run came from, if it says.
    pub fn source(&self) -> Option<Uuid> {
        self.source
    }
    /// AB1, FB1: Save encounter gives this run, when it came from that encounter, the saved
    /// read-aloud text and notes. Prep reads them from here. The setup's technical details, the
    /// roster and every combat state stay. Returns whether the Prep text changed.
    pub fn follow_prep(&mut self, encounter: Uuid, prep: &str) -> bool {
        if self.source != Some(encounter) {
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
    pub fn configure_storage(
        &mut self,
        campaign: Uuid,
        directory: &Path,
        initiative: Initiative,
    ) -> Result<(), String> {
        self.fight.initiative = initiative;
        self.fight.storage = Some(Storage::new(
            directory.join(format!("{}.json", self.id)),
            directory
                .ancestors()
                .find(|path| path.is_dir())
                .ok_or("Campaign folder not found.")?
                .to_owned(),
            campaign,
            None,
        ));
        // A new file: a join of the old one ends.
        self.baseline_moved(None);
        self.save()
    }
    /// Set the campaign's inspiration rule, before the run is first saved.
    pub fn set_inspiration(&mut self, inspiration: Option<Inspiration>) {
        self.inspiration = inspiration;
    }
    pub fn guard_campaign(&mut self, root: &Path) {
        if let Some(storage) = &mut self.fight.storage {
            storage.root = root.to_owned();
        }
        if self.fight.state.phase == Phase::Setup
            && let Some(source) = self.source
            && let Ok((entries, _)) = splat::content::read_directory(root)
            && let Some(entry) = entries.iter().find(|entry| entry.id == source)
        {
            self.roster_source = Some((root.to_owned(), entry.path.clone()));
            for participant in &self.fight.state.participants {
                self.roster_names.insert(
                    participant.definition.id.to_string(),
                    participant.definition.name.clone(),
                );
            }
            for entry in &entries {
                self.roster_names
                    .insert(entry.id.to_string(), entry.name.clone());
                if let Some(key) = &entry.key {
                    self.roster_names.insert(key.clone(), entry.name.clone());
                }
            }
            self.refresh_roster_faults();
        }
    }
    /// The campaign's reads that the run shows (its encounter groups, its XP budget table and
    /// party), from the Encounters page's snapshot `from`. The page hands them on every frame;
    /// only another snapshot gives them new revisions, so the Arrivals caches are worked out
    /// again once per read, also while Arrivals is closed (not by comparing addresses).
    pub fn set_reads(
        &mut self,
        from: Uuid,
        groups: &Arc<Vec<Arc<RunGroup>>>,
        scale: &Arc<crate::difficulty::Scale>,
    ) {
        if self.reads_from == Some(from) {
            return;
        }
        self.reads_from = Some(from);
        self.set_groups(Arc::clone(groups));
        self.set_scale(Arc::clone(scale));
    }
}

impl Fight {
    fn count_step(&mut self) {
        self.revision.revise(|steps| {
            *steps += 1;
            crate::design::memo::Changed::Yes
        });
    }
}

impl Run {
    fn set_groups(&mut self, groups: Arc<Vec<Arc<RunGroup>>>) {
        self.groups = Some(groups);
        self.groups_read
            .revise(|()| crate::design::memo::Changed::Yes);
    }
    /// A new read of the scale: a new revision.
    fn set_scale(&mut self, scale: Arc<crate::difficulty::Scale>) {
        self.scale = Some(scale);
        self.scale_read
            .revise(|()| crate::design::memo::Changed::Yes);
    }
    pub fn set_roster_names(&mut self, revision: Uuid, names: &BTreeMap<String, String>) {
        if self.roster_names_revision != Some(revision) {
            self.roster_names.extend(names.clone());
            self.roster_names_revision = Some(revision);
            self.roster_stamp = None;
        }
    }
    pub fn refresh_roster_faults(&mut self) {
        let Some(path) = self
            .roster_source
            .as_ref()
            .map(|(root, path)| root.join(path))
        else {
            return;
        };
        let path = &path;
        // A moved or deleted encounter file can no longer be repaired here; its old faults
        // must not block Begin. The run's own participants are complete.
        let Ok(metadata) = fs::metadata(path) else {
            self.roster_faults.clear();
            self.roster_fault_keys.clear();
            self.roster_stamp = None;
            return;
        };
        let stamp = (metadata.modified().ok(), metadata.len());
        if self.roster_stamp == Some(stamp) {
            return;
        }
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(entry) = Entry::parse(&path.to_string_lossy(), &text)
        {
            self.roster_faults = crate::encounters::roster_faults(&entry, &self.roster_names);
            self.roster_fault_keys = roster_fault_keys(&entry, &self.roster_faults);
            self.roster_stamp = Some(stamp);
        }
    }
    /// The line of the unread roster row this participant came from, if it did.
    pub fn roster_fault_line(&self, key: &str) -> Option<usize> {
        self.roster_fault_keys.get(key).copied()
    }
    fn roster_blocked(&self) -> Option<&'static str> {
        (!self.roster_faults.is_empty()).then_some("Fix the unread row first.")
    }
    /// The run in memory as its file holds it.
    fn saved_form(&self, campaign: Uuid) -> Result<SavedRun, String> {
        let steps: Vec<_> = self.fight.history.iter().map(UndoStep::kept).collect();
        self.saved_form_of(campaign, &self.fight.state, &steps)
    }
    /// The run as its file would hold it with `state` and `steps` (its Undo stack, oldest
    /// first) in place of its own: the one file form of a save, of an Undo (the stack without
    /// its newest step) and of a step that must be on disk before it shows (the stack with the
    /// staged step).
    fn saved_form_of(
        &self,
        campaign: Uuid,
        state: &State,
        steps: &[undo::Kept<'_>],
    ) -> Result<SavedRun, String> {
        Ok(SavedRun {
            rest_order: self.rest_order,
            version: 1,
            recovery: self.recovery.clone(),
            campaign,
            id: self.id,
            name: self.name.clone(),
            source: self.source,
            initiative: self.fight.initiative.clone(),
            inspiration: self.inspiration,
            state: state.clone(),
            setup_details: self.setup_details.clone(),
            keep_party_synced: self.keep_party_synced,
            stopped_players: Vec::new(),
            spent_inspiration: self.spent_inspiration.clone(),
            undo: Some(undo::save(steps, state, UNDO_FILE_BYTES)?),
        })
    }
    /// Whether the run in memory is what `bytes` (a file of it) hold.
    fn is_held_in(&self, bytes: &[u8]) -> bool {
        let Some(campaign) = self.fight.storage.as_ref().map(|storage| storage.campaign) else {
            return false;
        };
        let held = serde_json::from_slice::<serde_json::Value>(bytes).ok();
        let now = self
            .saved_form(campaign)
            .ok()
            .and_then(|saved| serde_json::to_value(saved).ok());
        held.is_some() && held == now
    }
    pub fn save(&mut self) -> Result<(), String> {
        let Some(storage) = &self.fight.storage else {
            return Err("This run has no save location.".into());
        };
        if !self.fight.dirty {
            return Ok(());
        }
        let bytes = file_bytes(self.saved_form(storage.campaign))?;
        let unsynced = match self.fight.write_run_file(&bytes) {
            Ok(unsynced) => unsynced,
            Err(WriteFault::Changed) => return Err(DISK_CONFLICT.into()),
            Err(WriteFault::FolderGone) => {
                let root = self
                    .fight
                    .storage
                    .as_ref()
                    .map(|storage| storage.root.display());
                return Err(format!(
                    "Campaign or run folder is gone: {}. Edit the run folder before saving.",
                    root.map(|root| root.to_string()).unwrap_or_default()
                ));
            }
            Err(WriteFault::Failed(words) | WriteFault::NotRestored(words)) => return Err(words),
        };
        self.baseline_moved(Some(Bytes::New(bytes)));
        self.fight.dirty = false;
        self.copy_failure = None;
        unsynced.map_or(Ok(()), Err)
    }
}

impl Fight {
    /// The one write of the run file, whole, through the one conditional write
    /// (`file_batch::write`): only while the file holds the bytes the run last wrote or read (its
    /// baseline; no file while it has none). `Ok(Some(words))`: on disk, but the system did not
    /// confirm the folder. A changed file, or one that could not go back, marks the conflict.
    /// The caller moves the baseline.
    fn write_run_file(&mut self, bytes: &[u8]) -> Result<Option<String>, WriteFault> {
        // The one conditional write: it checks the very file it replaces (`file_batch`).
        use splat_campaign::file_batch::{Refusal, Written, write};
        let storage = self
            .storage
            .as_ref()
            .ok_or_else(|| WriteFault::Failed("This run has no save location.".into()))?;
        let parent = storage
            .path
            .parent()
            .ok_or_else(|| WriteFault::Failed("Invalid run location".into()))?;
        if !storage.root.is_dir() {
            return Err(WriteFault::FolderGone);
        }
        fs::create_dir_all(parent).map_err(|e| {
            WriteFault::Failed(splat_content::file_fault::on_make_folder(parent)(e))
        })?;
        let path = &storage.path;
        let written = match write(path, storage.baseline().map(|bytes| &**bytes), bytes) {
            Written::Done(()) => Ok(None),
            // On disk: the caller moves the baseline, then shows the folder's fault.
            outcome @ Written::Unsynced(..) => Ok(outcome.words(path)),
            Written::Refused(Refusal::Changed | Refusal::Exists) => Err(WriteFault::Changed),
            Written::Refused(refusal @ (Refusal::Unreadable(_) | Refusal::Io(_))) => {
                Err(WriteFault::Failed(refusal.words(path)))
            }
            // Another file is kept beside; the run meets the file as it is now.
            outcome @ Written::NotRestored { .. } => Err(WriteFault::NotRestored(
                outcome.words(path).unwrap_or_default(),
            )),
        };
        if matches!(
            written,
            Err(WriteFault::Changed | WriteFault::NotRestored(_))
        ) {
            self.disk_conflict = true;
        }
        written
    }
}

impl Run {
    /// The file changed under this run, and the DM keeps this run: it replaces the file.
    pub fn keep_this_run(&mut self) -> Result<(), String> {
        self.copy_failure = None;
        let storage = self
            .fight
            .storage
            .as_mut()
            .ok_or("This run has no save location.")?;
        let read = match fs::read(&storage.path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(splat_content::file_fault::on_read(&storage.path)(e)),
        };
        self.baseline_moved(read.map(Bytes::New));
        self.fight.disk_conflict = false;
        self.undo_refused = None;
        self.fight.dirty = true;
        self.error = None;
        self.save()
    }
    /// The file changed under this run, and the DM keeps both: this run gets a new file
    /// beside it, and the changed file stays as it is.
    pub fn save_as_new_run(&mut self) -> Result<(), String> {
        let before = (self.fight.disk_conflict, self.fight.dirty);
        self.write_recovery_copy().map_err(|cause| {
            (self.fight.disk_conflict, self.fight.dirty) = before;
            let directory = self
                .path()
                .and_then(std::path::Path::parent)
                .map(|path| format!(" in {}", path.display()))
                .unwrap_or_default();
            let why = format!(
                "Splat could not save a new file{directory}. {cause} Check the folder and try again."
            );
            self.copy_failure = Some(why.clone());
            self.error = Some(why.clone());
            why
        })
    }

    fn write_recovery_copy(&mut self) -> Result<(), String> {
        let storage = self
            .fight
            .storage
            .as_mut()
            .ok_or("This run has no save location.")?;
        let id = crate::hermetic::new_uuid();
        let directory = storage.path.parent().ok_or("Invalid run location")?;
        let now = crate::hermetic::now();
        let time = calendar_time(now);
        let time = time.replace([' ', ':'], "-");
        let path = directory.join(format!("{time}-{:02}-UTC-{id}.json", now % 60));
        let base_name = self
            .name
            .split(" · saved ")
            .next()
            .unwrap_or(&self.name)
            .to_owned();
        let copy_number = fs::read_dir(directory)
            .map_err(splat_content::file_fault::on_read(directory))?
            .filter_map(Result::ok)
            .filter_map(|file| read_saved(&file.path(), storage.campaign).ok())
            .filter(|saved| saved.name.split(" · saved ").next() == Some(base_name.as_str()))
            .map(|saved| saved.recovery.number(&saved.name))
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        // The window's run holds its new file, which it makes (news to the list at once); the
        // old file stays held until this ends: the list reads it again then (`Live`).
        let held = storage.hold.is_some();
        let old_hold = std::mem::replace(
            &mut storage.hold,
            held.then(|| splat_campaign::changes::Live::hold(path.clone(), None)),
        );
        let old_path = std::mem::replace(&mut storage.path, path);
        let old_baseline = storage.baseline().cloned();
        self.baseline_moved(None);
        let old_id = std::mem::replace(&mut self.id, id);
        let old_recovery = self.recovery.clone();
        self.recovery.copied_from = Some(old_id);
        self.recovery.copy_number = copy_number;
        let old_name = std::mem::replace(&mut self.name, base_name);
        self.changed();
        match self.save() {
            Ok(()) => {
                self.fight.disk_conflict = false;
                self.undo_refused = None;
                self.error = None;
                Ok(())
            }
            Err(error) => {
                let storage = self.fight.storage.as_mut().expect("storage was set above");
                storage.path = old_path;
                storage.hold = old_hold;
                self.baseline_moved(old_baseline.map(Bytes::Kept));
                self.id = old_id;
                self.name = old_name;
                self.recovery = old_recovery;
                self.error = Some(error.clone());
                Err(error)
            }
        }
    }
    /// This run is the window's open run from now on: it holds its file (`Storage::hold`). Only
    /// the Encounters page can make the token, where it installs the run, so a run read only to
    /// list it can never hold.
    pub fn hold_file(&mut self, _: crate::encounters::InWindow) {
        if let Some(storage) = self.fight.storage.as_mut()
            && storage.hold.is_none()
        {
            storage.hold = Some(splat_campaign::changes::Live::hold(
                storage.path.clone(),
                storage.baseline().map(|bytes| &**bytes),
            ));
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_disk_conflict(&mut self, on: bool) {
        self.fight.disk_conflict = on;
    }

    /// A run with this set cannot be saved as it stands.
    pub fn has_disk_conflict(&self) -> bool {
        self.fight.disk_conflict
    }
    /// Why the run must stay open. Closing drops the worker, so anything it has not
    /// confirmed would be lost with no message.
    pub fn close_block(&self) -> Option<&'static str> {
        // Stranded changes warn instead. They cannot leave without a session, and that must
        // not trap the run.
        self.fight
            .syncs
            .values()
            .any(crate::combat_sync::CombatSync::blocks_close)
            .then_some(CLOSE_BLOCKED)
    }
    /// What `Sync party` does now. A running sync is never restarted: starting one drops
    /// its pending writes and any open conflict.
    pub fn party_sync_plan(&self) -> PartySync {
        let linked = self.linked_participants();
        let on = |i: &usize| self.fight.syncs.get(i).is_some_and(|s| s.enabled);
        // Disconnection, one failed sheet or a completed sheet at the end
        // of the fight must never hide the stop control for the others.
        if self.keep_party_synced || self.ended() {
            return PartySync::Stop(
                linked
                    .into_iter()
                    .filter(|i| {
                        self.fight
                            .syncs
                            .get(i)
                            .is_some_and(|s| s.enabled || s.session_lost())
                    })
                    .collect(),
            );
        }
        let off: Vec<usize> = linked.iter().copied().filter(|i| !on(i)).collect();
        // With the whole party off, Sync party retries every sheet. A read
        // error from the last session cannot leave one player behind.
        if off.len() == linked.len() {
            return PartySync::Start(off);
        }
        // A sync that stopped itself has said why. It is not started again by this action
        // while others run, or it would stop again at once.
        let startable: Vec<usize> = off
            .iter()
            .copied()
            .filter(|i| {
                self.fight
                    .syncs
                    .get(i)
                    .is_none_or(|s| s.error.is_none() || s.session_lost())
            })
            .collect();
        if !startable.is_empty() {
            PartySync::Start(startable)
        } else {
            PartySync::Stop(linked.into_iter().filter(|i| on(i)).collect())
        }
    }
    /// A saved run with its Undo steps, to go on with it.
    pub fn open(path: &Path, campaign: Uuid) -> Result<Self, String> {
        let (mut run, saved_undo) = Self::load(path, campaign)?;
        match saved_undo.map(|saved| undo::read(&saved, &run.fight.state, UNDO_MEMORY_BYTES)) {
            Some(Some(steps)) => {
                for step in steps {
                    let id = run.fight.record_step();
                    run.fight.history.push(UndoStep {
                        before: step.before,
                        label: step.label,
                        from_sheet: step.from_sheet,
                        target: step.target,
                        id,
                        file: StepFile {
                            before: Before::Rebuilt(Rebuilt::Reopened),
                            displaced: None,
                        },
                    });
                }
                run.fight.saved_steps = run.fight.history.len();
            }
            None => run.fight.no_saved_undo = Some(UNDO_NOT_KEPT),
            // The run is whole without them. It says so, and the next save leaves them out.
            Some(None) => {
                run.fight.no_saved_undo = Some(UNDO_UNREAD_REASON);
                run.fight.undo_unread = true;
                run.fight.state.log.push(UNDO_UNREAD.into());
                run.fight.dirty = true;
            }
        }
        Ok(run)
    }
    /// A saved run without its Undo steps, which stay as the file's text.
    pub fn load(
        path: &Path,
        campaign: Uuid,
    ) -> Result<(Self, Option<Box<serde_json::value::RawValue>>), String> {
        Self::from_bytes(path, read_saved_bytes(path)?, campaign)
    }
    /// `load` of the bytes `bytes` read from `path`.
    fn from_bytes(
        path: &Path,
        bytes: Vec<u8>,
        campaign: Uuid,
    ) -> Result<(Self, Option<Box<serde_json::value::RawValue>>), String> {
        let mut saved = splat_campaign::encounter_run::reopen_file(path, &bytes, campaign)?;
        let saved_undo = saved.undo.take();
        let panel = match saved.state.phase {
            Phase::Setup => Panel::Encounter,
            Phase::Running => Panel::Reference,
            Phase::Ended { .. } => Panel::Log,
        };
        let mut run = Self::from_state(saved.id, saved.name, saved.state, saved.setup_details);
        run.source = saved.source;
        run.recovery = saved.recovery;
        run.fight.initiative = saved.initiative;
        run.inspiration = saved.inspiration;
        run.spent_inspiration = saved.spent_inspiration;
        run.page.selected = match run.fight.state.phase {
            Phase::Running => run.fight.state.order[run.fight.state.cursor],
            _ => 0,
        };
        run.fight.storage = Some(Storage::new(
            path.into(),
            path.parent().ok_or("Invalid run location")?.to_owned(),
            campaign,
            Some(bytes),
        ));
        run.fight.dirty = false;
        run.rest_order = saved.rest_order;
        run.page.panel = panel;
        run.page.focus_amount = true;
        run.keep_party_synced = saved.keep_party_synced;
        run.page.scroll_to_selected = true;
        run.reopened = true;
        Ok((run, saved_undo))
    }
    /// The campaign's saved runs, or why the folder cannot be listed (R41: a folder that is not
    /// there against one that is there and cannot be read). A file that does not read is kept
    /// apart from the runs (`RunFolder::unread`), so no list can leave it out unnamed and no
    /// count of runs holds it (#1165).
    pub fn list(directory: &Path, campaign: Uuid) -> Result<RunFolder, RunFolderFault> {
        let unreadable = |error: std::io::Error| RunFolderFault::unreadable(directory, &error);
        let entries = RunFolderFault::read(directory)?;
        let mut runs = Vec::new();
        let mut unread = Vec::new();
        let mut close_order = BTreeMap::new();
        let mut copy_numbers = BTreeMap::new();
        let mut changed_elsewhere = BTreeSet::new();
        for file in entries {
            let path = file.map_err(unreadable)?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let modified = crate::hermetic::file_time(&path);
                // A row needs no Undo steps, so the list does not rebuild them.
                match RunFile::read(&path, campaign) {
                    RunFile::Read(run) => {
                        close_order.insert(path.clone(), run.recovery.closed_order);
                        copy_numbers.insert(path.clone(), run.recovery.number(&run.name));
                        if let Some(original) = run.recovery.copied_from {
                            changed_elsewhere.insert(original);
                        }
                        runs.push(run.info(path, modified, true));
                    }
                    RunFile::Unread(file) => unread.push(file),
                }
            }
        }
        unread.sort_by(|a: &UnreadRunFile, b| a.path.cmp(&b.path));
        let after_copy = |run: &SavedRunInfo| {
            copy_numbers
                .get(&run.path)
                .filter(|number| **number > 0)
                .map_or(0, |number| format!("Copy {number} · ").len())
        };
        for run in &mut runs {
            if run.id.is_some_and(|id| changed_elsewhere.contains(&id)) {
                run.label.insert_str(
                    after_copy(run),
                    &format!(
                        "{} · ",
                        crate::design::save_row::SaveWord::ChangedOnDisk.words()
                    ),
                );
            }
        }
        let mut identities = BTreeMap::<Uuid, Vec<PathBuf>>::new();
        for run in &runs {
            if let Some(id) = run.id {
                identities.entry(id).or_default().push(run.path.clone());
            }
        }
        for run in &mut runs {
            if let Some(paths) = run
                .id
                .and_then(|id| identities.get(&id))
                .filter(|paths| paths.len() > 1)
            {
                run.label = format!(
                    "Duplicate identity: {} · {}",
                    paths
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    run.label
                );
            }
        }
        // The run closed last owns Resume, including recovery copies. Q-o: the list's heading
        // says the order (`Arranged::in_progress_order`); no row carries an order word.
        runs.sort_by(|a, b| {
            close_order
                .get(&b.path)
                .cmp(&close_order.get(&a.path))
                .then_with(|| b.saved_at.cmp(&a.saved_at))
                .then_with(|| a.encounter.cmp(&b.encounter))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.path.cmp(&b.path))
        });
        let all_recent = runs
            .iter()
            .filter(|run| run.standing == Standing::Unfinished)
            .all(|run| run.label.contains(" · Saved just now"));
        if all_recent {
            for run in &mut runs {
                if run.standing == Standing::Unfinished {
                    run.label = run.label.replace(" · Saved just now", "");
                }
            }
        }
        Ok(RunFolder { runs, unread })
    }
    /// This run as a row on the Encounters page, as it is now and not as its file has it.
    pub fn live_info(&self) -> Option<SavedRunInfo> {
        let path = self.path()?.to_path_buf();
        let saved_at = crate::hermetic::file_time(&path);
        Some(self.info(path, saved_at, false))
    }
    fn change_with_result(state: &State, label: &str, target: Option<&str>) -> String {
        target
            .filter(|name| label.ends_with(&format!("damage to {name}")))
            .and_then(|name| state.participants.iter().find(|p| p.name == name))
            .and_then(|p| p.hp())
            .map_or_else(|| label.to_owned(), |hp| format!("{label} ({hp} HP left)"))
    }

    pub fn info(&self, path: PathBuf, saved_at: Option<u64>, paused: bool) -> SavedRunInfo {
        let saved = saved_at.map_or_else(String::new, |at| {
            format!(
                " · Saved {}",
                crate::party::fetch_age(crate::hermetic::now().saturating_sub(at))
            )
        });
        let standing = if matches!(self.fight.state.phase, Phase::Ended { .. }) {
            Standing::Ended
        } else {
            Standing::Unfinished
        };
        let mut label = self.state_words(paused);
        if let Phase::Ended { outcome } = &self.fight.state.phase {
            if !outcome.trim().is_empty() {
                label = format!("{outcome} · {label}");
            }
        } else if paused
            && let Some(last) = self
                .fight
                .state
                .last_change
                .as_ref()
                .or_else(|| self.fight.state.log.last())
        {
            let round_prefix = format!("Round {}: ", self.fight.state.round);
            let last = last.strip_prefix(&round_prefix).unwrap_or(last);
            label.push_str(&format!(" · {LAST_CHANGE}{last}"));
        }
        label.push_str(&saved);
        let legacy = self.name.split_once(" · saved ");
        let copy_number = self.recovery.number(&self.name);
        if copy_number > 0 {
            label.insert_str(0, &format!("Copy {copy_number} · "));
        }
        SavedRunInfo {
            id: Some(self.id),
            source: self.source,
            encounter: legacy
                .map_or(self.name.as_str(), |(name, _)| name)
                .to_owned(),
            label,
            standing,
            setup: matches!(self.fight.state.phase, Phase::Setup),
            saved_at,
            unsent: self.unsent_in_save(),
            // The bytes this run last read or saved: what the row shows.
            seen: self
                .fight
                .storage
                .as_ref()
                .and_then(|storage| storage.baseline())
                .map(|bytes| splat_campaign::file_batch::Print::of(bytes)),
            path,
        }
    }
    /// Who holds values that D&D Beyond did not confirm, in a run that keeps the party matched.
    /// With its file gone, nothing else has these values.
    fn unsent_in_save(&self) -> Vec<String> {
        if !self.keep_party_synced {
            return Vec::new();
        }
        self.unsent_players().map(|(_, p)| p.name.clone()).collect()
    }

    fn unsent_players(&self) -> impl Iterator<Item = (usize, &Participant)> {
        self.fight
            .state
            .participants
            .iter()
            .enumerate()
            .filter(|(_, p)| remote_identity(p).is_some())
            // As a first read would judge it. Before any match, a difference from the start
            // is the DM's.
            .filter(|(_, p)| match &p.started {
                Some(started) if p.combat_values.is_empty() => {
                    !shadow_differences(&SheetShadow::of(p), started).is_empty()
                }
                _ => {
                    !p.combat_values.is_empty()
                        && !groups_that_differ(p, &p.combat_values, p.max_hp).is_empty()
                }
            })
    }
}

/// Why Prep's `Edit encounter` did not open the run's encounter.
#[derive(Clone, Debug, PartialEq)]
pub enum PrepRefusal {
    /// An unsaved draft holds the editor (the shared recipe's kind, so the words are always
    /// that draft's). It ends when no draft blocks.
    Draft(crate::design::Unsaved),
    /// Another cause, such as an encounter that is gone: its words.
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

/// The start of a paused run's last change in its list label.
pub(crate) const LAST_CHANGE: &str = "Last: ";

/// Recent saves use the same age words as sheets. Older saves use a short UTC date. With the
/// words, the time they next change (issue #1048): `None` for a date, which never changes.
pub(crate) fn saved_time(at: u64, now: u64) -> (String, Option<u64>) {
    let date = (at / 86_400 + 2) * 86_400;
    if now >= date {
        return (calendar_date(at), None);
    }
    let age = now.saturating_sub(at);
    let next_age = match age {
        0..60 => 60,
        60..3600 => (age / 60 + 1) * 60,
        3600..86400 => (age / 3600 + 1) * 3600,
        86400..172800 => 172_800,
        _ => (age / 86_400 + 1) * 86_400,
    };
    (
        crate::party::fetch_age(age),
        Some(at.saturating_add(next_age).min(date)),
    )
}

/// The clock that kept age words were made at, and the time the first of them changes (issue
/// #1048). The words hold only while the clock is in `made..until`: a clock set back before
/// `made` makes them again, as the next change of a word does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WordsClock {
    made: u64,
    until: u64,
}

impl WordsClock {
    /// Words made at `made`, the first of which changes at `until` (`None`: none changes).
    pub fn new(made: u64, until: Option<u64>) -> Self {
        Self {
            made,
            until: until.unwrap_or(u64::MAX),
        }
    }

    /// The clock to make the words at, seen at `now`: the one they were made at while they
    /// still hold, else `now`.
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
    /// A participant's name, maximum HP and presence, for a test of what reached the run.
    pub fn participant_stats(&self, index: usize) -> (String, Option<i64>, bool) {
        let p = &self.fight.state.participants[index];
        (p.name.clone(), p.max_hp, p.present)
    }
    /// How many participants the run holds.
    pub fn participant_count(&self) -> usize {
        self.fight.state.participants.len()
    }
    /// Each participant's roll key when each rolls on its own (`Grouping::Individual`).
    pub fn individual_roll_keys(&self) -> Vec<String> {
        self.fight
            .state
            .participants
            .iter()
            .map(|p| Self::roll_key(p, Grouping::Individual))
            .collect()
    }
    pub fn keeps_party_synced(&self) -> bool {
        self.keep_party_synced
    }
    pub fn hp_of(&self, index: usize) -> Option<i64> {
        self.fight.state.participants[index].hp()
    }
    pub fn simulate_connection(&mut self) {
        self.simulate_connection = true;
    }

    /// The run keeps no Undo steps, and their footer results end, as after an Undo of each.
    pub fn simulate_no_steps(&mut self) {
        for step in std::mem::take(&mut self.fight.history) {
            self.fight.end_step_result(step.id);
        }
    }
    /// The live empty-history state before any reopen or sheet-update boundary.
    pub fn simulate_fresh_live_history(&mut self) {
        assert_eq!(self.fight.state.phase, Phase::Running);
        self.simulate_no_steps();
        self.reopened = false;
        self.fight.no_saved_undo = None;
        self.fight.undo_stopped = false;
    }
    pub fn simulate_untimed(&mut self) -> Vec<Vec<Condition>> {
        self.fight
            .state
            .participants
            .iter_mut()
            .map(|p| {
                let untimed = p.conditions.iter().map(|c| c.name().into()).collect();
                std::mem::replace(&mut p.conditions, untimed)
            })
            .collect()
    }
    pub fn simulate_conditions(&mut self, conditions: Vec<Vec<Condition>>) {
        for (p, conditions) in self.fight.state.participants.iter_mut().zip(conditions) {
            p.conditions = conditions;
        }
    }
    pub fn simulate_rename(&mut self, name: &str, to: &str) {
        let participant = self
            .fight
            .state
            .participants
            .iter_mut()
            .find(|p| p.name == name)
            .expect("participant in this run");
        participant.name = to.to_owned();
        // A rename in play is a step, which counts in `revision`.
        self.fight.count_step();
    }
    /// A read of this sheet with the damage it had at the last match, plus `more_damage`. Test
    /// builds have no live sheet, so this goes through the same comparison that a live read does.
    pub fn simulate_read(&mut self, name: &str, more_damage: i64) {
        let (index, participant) = self
            .fight
            .state
            .participants
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
            .expect("participant in this run");
        let (_, character) = remote_identity(participant).expect("D&D Beyond participant");
        let max_hp = participant.max_hp.unwrap_or(1);
        let damage = participant
            .combat_values
            .get("hp")
            .and_then(|hp| hp["removedHitPoints"].as_i64())
            .unwrap_or(0);
        let sync = self.fight.syncs.get_mut(&index).expect("a running sync");
        sync.stop_simulating();
        sync.simulate_read(
            character.parse().expect("numeric ID"),
            max_hp,
            damage + more_damage,
        );
    }
    #[cfg(test)]
    fn stop_simulating_sync(&mut self) {
        self.fight
            .syncs
            .values_mut()
            .for_each(crate::combat_sync::CombatSync::stop_simulating);
    }
    /// How many lines the Log has.
    #[cfg(any(test, feature = "test-support"))]
    pub fn log_len(&self) -> usize {
        self.fight.state.log.len()
    }
    pub fn simulate_error(&mut self, message: &str) {
        self.error = (!message.is_empty()).then(|| message.to_owned());
    }
    /// Show one participant in a sync state test builds cannot reach by themselves.
    pub fn simulate_sync_state(&mut self, name: &str, state: crate::combat_sync::SyncState) {
        let (index, participant) = self
            .fight
            .state
            .participants
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
            .expect("participant in this run");
        let (_, character) = remote_identity(participant).expect("D&D Beyond participant");
        let max_hp = participant.max_hp.unwrap_or(1);
        let damage = max_hp - participant.hp().unwrap_or(max_hp);
        self.fight.syncs.insert(
            index,
            crate::combat_sync::CombatSync::simulated_state(
                state,
                character.parse().expect("numeric ID"),
                max_hp,
                damage,
            ),
        );
    }
    /// Give one participant a D&D Beyond conflict, as the sync panel would show it.
    pub fn simulate_sync_conflict(&mut self, name: &str) {
        self.simulate_sync_state(name, crate::combat_sync::SyncState::Conflict);
    }
}

/// A saved run in its second round, written by the same commands the DM controls use.
#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    participants: Vec<(Participant, i64)>,
) -> Result<(), String> {
    write_in_progress_run_with(
        campaign,
        directory,
        name,
        participants,
        &format!("# {name}\n\nPhases and completion are resolved manually."),
    )
}

/// A fixture run's ID comes from its campaign and name, so its file is the same on every run of
/// a test. It takes no ID from `hermetic::new_uuid`, so the seeded IDs and dice that follow do
/// not move. Two runs of one name in one campaign would share a file, so the second is refused.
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

/// As `write_in_progress_run`, with the encounter's own text.
#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run_with(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    participants: Vec<(Participant, i64)>,
    details: &str,
) -> Result<(), String> {
    write_in_progress_run_marked(campaign, directory, name, participants, details, &[])
}

impl Run {
    /// Typed words as a run saved before effects kept them: a label, whatever its end says,
    /// with that version's Log line and Undo step. A fixture of an older run file.
    #[cfg(any(test, feature = "test-support"))]
    fn label_as_older_run(&mut self, index: usize, words: &str) -> Result<(), String> {
        let mut next = self.fight.state.clone();
        let p = next
            .participants
            .get_mut(index)
            .ok_or("Participant is missing.")?;
        p.conditions.push(Condition::Label(words.to_owned()));
        let undo_label = format!("{words} on {}", p.name);
        let target = Some(p.name.clone());
        let line = format!("{}: Condition added: {words}.", p.shown_name());
        next.log.push(line);
        next.last_change = Some(Self::change_with_result(
            &next,
            &undo_label,
            target.as_deref(),
        ));
        self.notice = None;
        let before = std::mem::replace(&mut self.fight.state, next);
        self.keep_own_step(before, (undo_label, target), false);
        self.notice_summary = None;
        self.fight.last_initiative = None;
        self.fight.dirty = true;
        self.error = None;
        self.dock.reroll = None;
        Ok(())
    }
}

/// As `write_in_progress_run_with`, with words an older run kept as conditions, by roster
/// index.
#[cfg(any(test, feature = "test-support"))]
pub fn write_in_progress_run_marked(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    participants: Vec<(Participant, i64)>,
    details: &str,
    marks: &[(usize, &str)],
) -> Result<(), String> {
    let (participants, initiatives): (Vec<_>, Vec<_>) = participants.into_iter().unzip();
    let mut run = Run::new(name.into(), participants, details.to_owned())?;
    run.id = fixture_run_id(campaign, directory, name)?;
    // The test campaign uses the SRD 5.2.1 package, whose inspiration rule is a reroll.
    run.set_inspiration(Some(Inspiration::Reroll));
    run.fight.state.random = Random::seeded(20_260_101);
    for (index, total) in initiatives.into_iter().enumerate() {
        run.apply(Command::Initiative(index, Some(total)))?;
    }
    run.apply(Command::Begin)?;
    for (index, words) in marks {
        run.label_as_older_run(*index, words)?;
    }
    let first = run.fight.state.order[0];
    run.apply(Command::Note(first, "Holding the bridge.".into()))?;
    run.apply(Command::Next)?;
    let enemy = run.fight.state.order[run.fight.state.cursor];
    run.apply(Command::Damage(enemy, 9))?;
    run.apply(Command::Condition(enemy, "Prone".into()))?;
    run.apply(Command::Next)?;
    let caster = run.fight.state.order[run.fight.state.cursor];
    run.apply(Command::Concentration(caster, true))?;
    for _ in 0..run.fight.state.order.len() {
        run.apply(Command::Next)?;
    }
    run.configure_storage(campaign, directory, Initiative::default())
}

/// A run that has ended, for test scenes. It says what the timeline records about it.
#[cfg(any(test, feature = "test-support"))]
pub fn write_ended_run(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Option<Uuid>,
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

/// As `write_ended_run`, with several participants and the encounter's own text.
#[cfg(any(test, feature = "test-support"))]
pub fn write_ended_run_with(
    campaign: Uuid,
    directory: &Path,
    name: &str,
    source: Option<Uuid>,
    outcome: &str,
    participants: Vec<Participant>,
    details: &str,
) -> Result<crate::timeline::RunFact, String> {
    let count = participants.len();
    let mut run = Run::new(name.into(), participants, details.to_owned())?;
    run.id = fixture_run_id(campaign, directory, name)?;
    run.fight.state.random = Random::seeded(20_260_101);
    run.source = source;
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
        while !run.fight.history.is_empty() {
            run.undo();
        }
        assert!(
            run.fight.step_results.is_empty(),
            "iter-28-R-steps: every undone step's result ends"
        );
    }

    /// Give row `row` a field of its stat block in every state of the run, its Undo steps too,
    /// such as `splat_stats` `save_constitution` or `splat_creature` `resistances_text`.
    pub(super) fn with_field(run: &mut Run, row: usize, group: &str, key: &str, value: Value) {
        for state in run
            .fight
            .history
            .iter_mut()
            .map(|step| &mut step.before)
            .chain([&mut run.fight.state])
        {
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
        Run::new("Ambush".into(), guards(), "DM notes".into()).unwrap()
    }

    #[test]
    fn commands_move_the_fight_without_a_page() {
        let mut fight = Fight::new(Fight::prepare(guards()).unwrap());
        let hp = fight.state.participants[0].hp().unwrap();
        for command in [
            Command::Initiative(0, Some(20)),
            Command::Initiative(1, Some(15)),
            Command::Initiative(2, Some(10)),
            Command::Begin,
            Command::Damage(0, 1),
            Command::Next,
        ] {
            let step = fight.stage(command, Vec::new()).unwrap();
            fight.commit(step);
        }
        assert_eq!(
            (
                fight.state.participants[0].hp(),
                fight.state.cursor,
                fight.history.len()
            ),
            (Some(hp - 1), 1, 6),
            "damage and the new turn each have their own fight step"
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
        run.came_from(id);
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
        let state = serde_json::to_value(&restored.fight.state).unwrap();
        assert!(restored.apply(Command::Begin).is_err());
        assert_eq!(serde_json::to_value(&restored.fight.state).unwrap(), state);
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
        assert_eq!(serde_json::to_value(&restored.fight.state).unwrap(), state);
        fs::rename(&moved, &source).unwrap();
        restored.refresh_roster_faults();
        assert_eq!(restored.roster_faults.len(), 2);
        fs::remove_file(&source).unwrap();
        restored.refresh_roster_faults();
        assert!(
            restored.roster_faults.is_empty(),
            "a deleted source clears stale faults"
        );
        assert_eq!(serde_json::to_value(&restored.fight.state).unwrap(), state);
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
        assert_eq!(restored.fight.state.phase, Phase::Running);
        assert_eq!(restored.fight.state.participants.len(), 3);
        assert_eq!(
            fs::read_to_string(dir.path().join("Ambush.md")).unwrap(),
            repaired
        );
    }

    /// Most tests start with the same three guards in initiative order.
    fn started() -> Run {
        let mut run = run();
        begin(&mut run);
        run
    }

    impl Run {
        /// Apply a step that must succeed. Report a refusal at the test's command.
        #[track_caller]
        fn play(&mut self, command: Command) {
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
        run.fight
            .history
            .iter()
            .map(|step| step.label.as_str())
            .collect()
    }
    /// A run read from its file has the Undo steps the run in memory has: each one's name,
    /// and the whole state before it.
    fn assert_same_undo(run: &Run, reopened: &Run) {
        assert!(
            !run.fight.history.is_empty(),
            "the run has steps to compare"
        );
        // One name per step: the same names are the same number of steps.
        assert_eq!(step_labels(reopened), step_labels(run));
        let from_sheet = |run: &Run| -> Vec<bool> {
            run.fight
                .history
                .iter()
                .map(|step| step.from_sheet)
                .collect()
        };
        assert_eq!(from_sheet(reopened), from_sheet(run));
        // Each step's row, which its Undo shortens from (review round 1 of PR 286): the file
        // gives it back from the one row the step changed.
        let rows: Vec<&str> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        for (at, (kept, read)) in run
            .fight
            .history
            .iter()
            .zip(&reopened.fight.history)
            .enumerate()
        {
            if kept
                .target
                .as_deref()
                .is_some_and(|name| rows.contains(&name))
            {
                assert_eq!(read.target, kept.target, "the row of step {at}");
            }
        }
        for (at, (kept, read)) in run
            .fight
            .history
            .iter()
            .zip(&reopened.fight.history)
            .enumerate()
        {
            assert_eq!(
                serde_json::to_value(&read.before).unwrap(),
                serde_json::to_value(&kept.before).unwrap(),
                "the state before step {at}, {}",
                kept.label
            );
        }
    }

    #[test]
    fn remote_choice_undo_names_one_or_many_characters() {
        let mut run = run();
        let before = run.fight.state.clone();
        run.fight.state.participants[0].set_hp(Some(8));
        run.reconcile_sync_history(&before, &[], &[0]);
        assert_eq!(run.undo_label(), "Undo: D&D Beyond HP for Guard 1");
        run.undo();
        assert_eq!(
            run.fight.state.participants[0].hp(),
            before.participants[0].hp()
        );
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
        let before = run.fight.state.participants[1].hp();
        run.play(Command::Damage(0, 8));
        assert_eq!(run.fight.state.participants[0].hp(), Some(12));
        assert_eq!(run.fight.state.participants[1].hp(), before);
        assert_ne!(
            run.fight.state.participants[0].name,
            run.fight.state.participants[1].name
        );
        assert_ne!(
            run.fight.state.participants[0].key,
            run.fight.state.participants[1].key
        );
    }
    #[test]
    fn damage_uses_temporary_hp_healing_caps_and_undo_restores_state() {
        let mut run = run();
        run.play(Command::Damage(0, 8));
        assert_eq!(
            (
                run.fight.state.participants[0].hp(),
                run.fight.state.participants[0].temporary_hp
            ),
            (Some(12), 0)
        );
        run.undo();
        assert_eq!(
            (
                run.fight.state.participants[0].hp(),
                run.fight.state.participants[0].temporary_hp
            ),
            (Some(17), 3)
        );
        run.play(Command::Heal(0, i64::MAX));
        assert_eq!(run.fight.state.participants[0].hp(), Some(20));
        run.play(Command::TempHp(0, 9));
        run.play(Command::TempHp(0, 4));
        assert_eq!(run.fight.state.participants[0].temporary_hp, 4);
        run.play(Command::Damage(0, i64::MAX));
        assert_eq!(run.fight.state.participants[0].hp(), Some(0));
        assert!(run.fight.state.participants[0].present); // zero HP still needs a turn for death saves
        let log = run.fight.state.log.clone();
        assert!(run.apply(Command::Damage(0, -1)).is_err());
        assert_eq!(run.fight.state.log, log);
        assert_eq!(run.fight.state.participants[0].successes, 1); // no guessed death-save ruling
        // HP from 0 starts the death saves over, by a heal or a typed value; another row's
        // saves stay, and Undo puts the saves back with the HP.
        let max = run.fight.state.participants[0].max_hp;
        run.play(Command::DeathSaves(0, 1, 2));
        run.fight.state.participants[1].set_hp(Some(0));
        run.play(Command::DeathSaves(1, 2, 1));
        run.play(Command::Heal(0, 3));
        let saves = |run: &Run, i: usize| {
            let p = &run.fight.state.participants[i];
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
    fn turns_wrap_skip_absent_keep_identity_and_do_not_grant_returning_actor_extra_turn() {
        let mut run = started();
        assert_eq!(run.current(), Some(0));
        run.play(Command::Presence(1, false));
        run.play(Command::Next);
        assert_eq!(run.current(), Some(2));
        assert_eq!(run.fight.state.round, 1);
        run.play(Command::Presence(1, true));
        run.play(Command::Next);
        assert_eq!(run.current(), Some(0));
        assert_eq!(run.fight.state.round, 2);
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        run.undo();
        assert_eq!(run.current(), Some(0));
        assert_eq!(run.fight.state.round, 2);
        for i in 0..3 {
            run.play(Command::Presence(i, false));
        }
        assert!(run.apply(Command::Next).is_err());
        assert_eq!(run.fight.state.round, 2);
    }
    #[test]
    fn a_dice_roll_stays_in_the_log_and_is_not_an_undo_step() {
        let mut run = started();
        let health = |run: &Run| {
            let p = &run.fight.state.participants[0];
            (p.hp(), p.temporary_hp)
        };
        let whole = health(&run);
        run.play(Command::Damage(0, 3));
        assert_ne!(health(&run), whole);
        let label = run.undo_label();
        let steps = run.fight.history.len();
        run.fight.state.random = Random::controlled([4, 5]);
        run.roll_dice("1d6").unwrap();
        let line = run.fight.state.log.last().cloned().unwrap();
        assert!(
            line.starts_with("DM roll 1d6:") && line.ends_with("= 4."),
            "{line}"
        );
        // The roll is not a step: Undo still names the damage.
        assert_eq!(run.fight.history.len(), steps);
        assert_eq!(run.undo_label(), label);
        run.undo();
        assert_eq!(health(&run), whole, "U takes back the damage");
        assert!(
            run.fight.state.log.contains(&line),
            "the roll stays in the Log"
        );
        // The dice go on, so the next roll is not the same one again.
        run.roll_dice("1d6").unwrap();
        assert!(run.fight.state.log.last().unwrap().ends_with("= 5."));
        // Other commands keep their Undo.
        run.play(Command::Heal(0, 1));
        assert_eq!(
            run.undo_label(),
            format!(
                "Undo: 1 healing to {}",
                run.fight.state.participants[0].name
            )
        );
        // A bad expression changes nothing.
        let log = run.fight.state.log.len();
        assert!(run.roll_dice("1d").is_err());
        assert_eq!(run.fight.state.log.len(), log);
    }
    #[test]
    fn initiative_requires_input_preserves_dm_ties_and_rolls_use_supplied_bonus_once() {
        let mut run = run();
        // Up to three names, then a count.
        let names: Vec<String> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.name.clone())
            .collect();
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
        run.fight.state.random = Random::controlled([12]);
        run.play(Command::RollInitiative(0));
        assert_eq!(run.fight.state.participants[0].initiative, Some(14));
        run.undo();
        run.play(Command::RollInitiative(0));
        assert_eq!(run.fight.state.participants[0].initiative, Some(14));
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
        run.fight.state.participants[0].max_hp = None;
        for i in 0..3 {
            run.play(Command::Initiative(i, Some(10)));
        }
        // The refusal names who is not ready, not a count.
        let name = run.fight.state.participants[0].name.clone();
        assert_eq!(
            run.apply(Command::Begin).unwrap_err(),
            format!("{name} needs valid HP.")
        );
        assert_eq!(run.setup_blocked(), Some(format!("{name} needs valid HP.")));
        assert!(run.apply(Command::Health(0, Some(21), Some(20))).is_err());
        // Someone absent needs neither HP nor initiative to begin; they are set on arrival.
        let mut absent = self::run();
        absent.fight.state.participants[0].set_hp(None);
        absent.fight.state.participants[0].max_hp = None;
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
        let absent_name = absent.fight.state.participants[0].name.clone();
        assert_eq!(
            absent.apply(Command::Presence(0, true)).unwrap_err(),
            format!("{absent_name} needs valid HP. {SET_HP_FIRST}"),
            "someone arrives with valid HP"
        );
        // Correct's two controls each send one value, with the other as it stands.
        absent.play(Command::Health(0, Some(9), None));
        absent.play(Command::Health(0, Some(9), Some(20)));
        absent.play(Command::Presence(0, true));
        absent.fight.state.participants[0].temporary_hp = 0;
        absent.play(Command::Damage(0, 1));
        // Every saved Undo state reads again, back to the arrival without HP.
        let mut absent = close_and_reopen(&mut absent, campaign);
        assert_eq!(absent.fight.state.participants[0].hp(), Some(8));
        for _ in 0..4 {
            absent.undo();
        }
        assert_eq!(absent.fight.state.participants[0].hp(), None);
        assert!(!absent.fight.state.participants[0].present);
        assert_eq!(absent.fight.state.phase, Phase::Running);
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
        assert!(run.fight.state.participants[0].concentrates());
        assert!(run.fight.state.participants[0].notes.contains("spell slot"));
        run.play(Command::RemoveCondition(0, 1));
        assert_eq!(run.fight.state.participants[0].conditions, vec!["Poisoned"]);
        assert!(
            run.apply(Command::Continue).is_err(),
            "a live fight has no ending to take away"
        );
        run.play(Command::End("Enemies fled".into()));
        assert!(matches!(run.fight.state.phase, Phase::Ended { .. }));
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .ends_with("Outcome: Enemies fled.")
        );
        assert!(run.apply(Command::Damage(0, 2)).is_err());
        run.undo();
        assert_eq!(run.fight.state.phase, Phase::Running);
        run.play(Command::Next);

        // F2: words with a time at their end are one entry with its count; an official
        // condition already on the row changes its time and adds nothing.
        let dir = tempfile::tempdir().unwrap();
        let mut run = super::tests::run();
        begin(&mut run);
        let campaign = stored(&mut run, dir.path());
        let names: Vec<String> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.name.clone())
            .collect();
        run.play(Command::Condition(0, "poisoned 2 rounds".into()));
        assert_eq!(
            run.undo_label(),
            format!("Undo: add effect Poisoned on {}", names[0])
        );
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned 2"]
        );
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
        // Undo of that step gives it back, also after a restart.
        run.play(Command::Next);
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned · last round"]
        );
        // A recharge and uses give no reminder.
        assert_eq!(
            reminders(&run).as_deref(),
            Some("Wis save DC 15 (Hold Person)")
        );
        let mut run = close_and_reopen(&mut run, campaign);
        run.undo();
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned 2"]
        );
        run.play(Command::Next);
        // An absent participant's count does not go down: its turn does not come.
        run.play(Command::Presence(0, false));
        for _ in 0..2 {
            run.play(Command::Next);
        }
        assert_eq!(run.current(), Some(1));
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned · last round"]
        );
        run.play(Command::Presence(0, true));
        for _ in 0..3 {
            run.play(Command::Next);
        }
        // At 0 it says so, in the row and the Log, and Splat removes nothing.
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned · time is up"]
        );
        let up = format!("{}: Poisoned · time is up.", names[0]);
        assert_eq!(
            run.fight
                .state
                .log
                .iter()
                .filter(|line| **line == up)
                .count(),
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
                run.fight.state.participants[2].conditions,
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
        assert_eq!(
            run.fight.state.participants[1].conditions[2],
            "Fire Breath spent"
        );
        run.play(Command::Recharge(1, 2));
        assert_eq!(
            run.undo_label(),
            format!("Undo: recharge roll for {}", names[1])
        );
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains(": Fire Breath: Rolled ")
        );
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
        assert!(run.fight.state.participants[0].conditions.is_empty());
        run.undo();
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned · time is up"]
        );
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
            assert_eq!(
                run.fight.state.participants[2].conc_saves().last(),
                Some(&dc),
                "{damage}"
            );
            assert_eq!(run.conc_save_dc(1), None, "only the row that took it");
        }
        assert_eq!(run.fight.state.participants[2].conc_saves(), [10, 15, 30]);
        assert_eq!(run.conc_save_dc(2), Some(10), "the oldest save first");
        assert_eq!(run.fight.state.conc_saves_after(2), 2);
        assert!(
            run.row_menu_sections(2)
                .iter()
                .any(|(heading, _)| heading == "Concentration save, DC 10, 2 more due after it"),
            "the menu says how many more are due"
        );
        run.undo();
        assert_eq!(
            run.fight.state.participants[2].conc_saves(),
            [10, 15],
            "Undo of a hit"
        );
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
        let log = run.fight.state.log.len();
        run.fight.state.random = Random::controlled([16]);
        run.row_choice(1, rolling::RowChoice::ConcRoll);
        assert!(
            !run.fight.state.participants[1].concentrates(),
            "19 is short of DC 20, so concentration ends: {:?}",
            &run.fight.state.log[log..]
        );
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration save failed for {}", names[1])
        );
        run.undo();
        let log = run.fight.state.log.len();
        run.fight.state.random = Random::controlled([17]);
        run.row_choice(1, rolling::RowChoice::ConcRoll);
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration save made for {}", names[1])
        );
        assert!(
            run.fight.state.log[log..]
                .iter()
                .any(|line| line.contains("Constitution save")),
            "the second roll is in the Log: {:?}",
            &run.fight.state.log[log..]
        );
        assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (None, Some(30)));
        run.undo();
        assert_eq!(
            (run.conc_save_dc(1), run.conc_save_dc(2)),
            (Some(20), Some(30))
        );
        run.play(Command::Damage(2, 24));
        assert_eq!(
            (run.conc_save_dc(2), run.fight.state.conc_saves_after(2)),
            (Some(30), 1),
            "new damage, a new save after the one owed"
        );
        run.play(Command::ConcSave(2, false));
        assert!(!run.fight.state.participants[2].concentrates());
        assert!(
            run.fight.state.participants[2].conc_saves().is_empty(),
            "a failed save ends the saves owed"
        );
        assert_eq!((run.conc_save_dc(1), run.conc_save_dc(2)), (Some(20), None));
        run.play(Command::Concentration(1, false));
        assert_eq!(run.conc_save_dc(1), None);
        assert!(
            run.fight.state.participants[1].conc_saves().is_empty(),
            "the end of concentration ends the saves owed"
        );
        run.fight.state.participants[0].name = "Guard damage bearer".into();
        run.play(Command::Concentration(0, true));
        let max = run.fight.state.participants[0].max_hp;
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
        let mut run = Run::new("Ambush".into(), participants, String::new()).unwrap();
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Poisoned", "Legendary actions 2 of 2", "Fire Breath ready"],
            "the stat block's counters"
        );
        begin(&mut run);
        // Row 2 joined late and has no initiative yet: it acts last.
        run.fight.state.participants[2].initiative = None;
        let names: Vec<String> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.name.clone())
            .collect();
        // Row 2 is held by row 1's spell (15): it goes down at the start of row 1's turn.
        run.play(Command::Condition(
            2,
            format!("Hold Person 2 rounds, start of {}’s turn", names[1]),
        ));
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
        let counters = |run: &Run| run.fight.state.participants[0].conditions[1..3].to_vec();
        assert_eq!(
            counters(&run),
            vec!["Legendary actions 1 of 2", "Fire Breath spent"]
        );
        run.play(Command::Next);
        let last = |run: &Run| run.fight.state.log.last().cloned().unwrap_or_default();
        assert!(
            last(&run).ends_with("’s turn."),
            "from 20 to 15 passes no count: {}",
            last(&run)
        );
        assert_eq!(
            run.fight.state.participants[2].conditions[1],
            "Hold Person · last round"
        );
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
        run.fight.state.random = Random::controlled([6]);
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
        assert_eq!(
            run.fight.state.participants[2].conditions[1],
            "Hold Person · last round"
        );
        run.play(Command::Next);
        assert_eq!(
            run.fight.state.participants[2].conditions[1],
            "Hold Person · time is up"
        );
        run.play(Command::Recharge(0, 2));
        run.fight.state.random = Random::controlled([1]);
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
        let fly = |run: &Run| run.fight.state.participants[1].conditions[1..].to_vec();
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
        let file = serde_json::to_string(&run.fight.state.participants[1]).unwrap();
        let reopened: Participant = serde_json::from_str(&file).unwrap();
        assert_eq!(
            reopened.conditions,
            run.fight.state.participants[1].conditions
        );
        run.undo();
        assert_eq!(fly(&run), vec!["Fly 1 of 2", "Fly 1 of 1", "Shield 1 of 1"]);
        run.undo();
        assert_eq!(fly(&run)[0], "Fly 2 of 2");
    }

    #[test]
    fn iter_2_b_concentration_undo_names_the_recorded_direction() {
        let mut run = run();
        let name = run.fight.state.participants[0].name.clone();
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
        assert!(run.fight.state.participants[0].concentrates());
        run.undo();
        assert!(!run.fight.state.participants[0].concentrates());
    }
    #[test]
    fn saved_run_roundtrip_keeps_combat_state() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut run = run();
        // A name and notes with straight marks, and a note with the grouping phrase.
        run.fight.state.participants[2].name = "Ka'ar".into();
        // A flag saved by an older Splat holds its line in its own words; a new flag starts with
        // it. Both come back as they were saved, each naming its line once. The definition is
        // what the creature is, the same before and after each step.
        let old_words = "Hit Points “about twenty” not read (line 19). Start with a number, such as 22 (4d8 + 4).";
        let new_words = "Line 19: Hit Points “about twenty” was not read. Start with a number, such as 22 (4d8 + 4).";
        Arc::make_mut(&mut run.fight.state.participants[0].definition).flags = vec![
            serde_json::from_value(serde_json::json!({"line": 19, "message": old_words})).unwrap(),
            splat::content::layout::Flag::unread(
                splat::content::layout::Field::HitPoints,
                19,
                "Hit Points",
                "about twenty",
                "Start with a number, such as 22 (4d8 + 4).",
            ),
        ];
        begin(&mut run);
        run.play(Command::Damage(0, 5));
        run.play(Command::Next);
        run.play(Command::Note(0, "Wait until Bob's turn.".into()));
        let grouping = Grouping::Explicit.label().replace('’', "'");
        run.play(Command::Note(2, format!("Roll {grouping} next time.")));
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = run.fight.storage.as_ref().unwrap().path.to_path_buf();
        let mut reopened = Run::open(&path, campaign).unwrap();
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
                run.fight.state.log.contains(line),
                "{line:?} in {:?}",
                run.fight.state.log
            );
        }
        let stored = fs::read_to_string(&path).unwrap();
        assert!(stored.contains("Guard 2’s turn.") && stored.contains("Bob's turn."));
        assert!(!reopened.needs_save());
        assert_eq!(reopened.undo_label(), "Undo: note on Ka'ar");
        assert_eq!(reopened.empty_undo_reason(), "Nothing to undo");
        let twice = close_and_reopen(&mut reopened, campaign);
        for read in [&reopened, &twice] {
            assert_eq!(
                serde_json::to_value(&read.fight.state).unwrap(),
                serde_json::to_value(&run.fight.state).unwrap()
            );
            assert_same_undo(&run, read);
            for line in &expected {
                assert!(
                    read.fight.state.log.contains(line),
                    "{line:?} in {:?}",
                    read.fight.state.log
                );
            }
            let flags: Vec<_> = read.fight.state.participants[0]
                .definition
                .flags
                .iter()
                .map(|flag| flag.message.as_str())
                .collect();
            assert_eq!(flags, [old_words, new_words]);
        }
        reopened.play(Command::Next);
        reopened.save().unwrap();
        let mut again = Run::open(&path, campaign).unwrap();
        assert_eq!(again.current(), Some(2));
        // After a second close, Undo goes back through steps from before the first one: the
        // turn, the two notes and the turn before them.
        for _ in 0..4 {
            again.undo();
        }
        let guard = again.fight.state.participants[0].name.clone();
        assert_eq!(again.undo_label(), format!("Undo: 5 damage to {guard}"));
        again.undo();
        let whole = &again.fight.state.participants[0];
        assert_eq!((whole.hp(), whole.temporary_hp), (Some(17), 3));
        assert_eq!(again.undo_label(), "Undo: start round 1");
        // The checker and the editor each reject valid JSON with a broken turn order.
        let external = fs::read(&path).unwrap();
        let mut broken: serde_json::Value = serde_json::from_slice(&external).unwrap();
        for row in broken["state"]["participants"].as_array_mut().unwrap() {
            row["definition"]["flags"] = serde_json::json!([]);
        }
        broken["undo"] = serde_json::Value::Null;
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
        assert!(Run::open(&path, Uuid::new_v4()).is_err());

        // #1138: a row owes concentration saves only while it concentrates, each DC from 10 to
        // 30 as the app writes them. A hand-edited queue outside that stops this file only.
        for (concentration, saves, spell, opens) in [
            (true, serde_json::json!([20, 10]), None, true),
            (true, serde_json::json!([15]), Some("Moonbeam"), true),
            (false, serde_json::json!([20]), None, false),
            (false, serde_json::json!([]), Some("Moonbeam"), false),
            (true, serde_json::json!([9]), None, false),
            (true, serde_json::json!([4294967295u64]), None, false),
        ] {
            let mut owed: serde_json::Value = serde_json::from_slice(&external).unwrap();
            owed["undo"] = serde_json::Value::Null;
            let row = &mut owed["state"]["participants"][0];
            row["concentration"] = concentration.into();
            row["conc_saves"] = saves.clone();
            row["conc_spell"] = spell.into();
            // A row that does not concentrate holds no spell and owes no save, whatever its
            // file says beside that (`Concentration`).
            let read: Participant = serde_json::from_value(row.clone()).unwrap();
            if !concentration {
                assert_eq!((read.conc_spell(), read.conc_saves()), (None, &[][..]));
            }
            if opens {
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
                assert_eq!(
                    read.err(),
                    Some(format!("{file}: {why}")),
                    "{concentration} {saves}"
                );
            }
        }
    }
    /// 20 participants with a printed stat block each, and a full Undo of 100 steps of play:
    /// damage, conditions, a group that arrives, standalone rolls, initiative corrections,
    /// table rolls and turns.
    fn long_fight(dir: &Path) -> (Run, PathBuf, Uuid) {
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = Entry::parse("Aboleth.md", source).unwrap();
        let participants = (0..18)
            .map(|i| {
                Participant::new(
                    format!("slot{i}"),
                    if i < 5 { "party" } else { "enemies" }.into(),
                    aboleth.clone(),
                    &Mapping::new(),
                    true,
                )
                .unwrap()
            })
            .collect();
        let mut run = Run::new("Long fight".into(), participants, "DM notes".into()).unwrap();
        for index in 0..18 {
            run.play(Command::Initiative(index, Some(20 - index as i64)));
        }
        run.play(Command::Begin);
        run.play(Command::AddGroup(guard_group("Reserve", 2), Some(1)));
        assert_eq!(run.fight.state.participants.len(), 20);
        for turn in 0..60 {
            let target = (turn * 7) % 20;
            run.play(Command::Damage(target, 1));
            if turn % 5 == 0 {
                run.play(Command::Condition(target, format!("Marked {turn}")));
                run.roll_dice("2d6 + 3").unwrap();
            }
            if turn % 12 == 0 {
                // A wrong initiative is corrected, and a table in a note is rolled on.
                run.play(Command::Initiative(target, Some(30 - turn as i64)));
                run.roll_table(crate::roll_table::TableRoll {
                    key: "gifts".into(),
                    dice: "1d6".into(),
                    typed: None,
                    rows: vec![crate::roll_table::RollRow {
                        min: 1,
                        max: 6,
                        text: "A potion".into(),
                    }],
                })
                .unwrap();
            }
            run.play(Command::Next);
        }
        assert_eq!(run.fight.history.len(), undo::LIMIT);
        let campaign = stored(&mut run, dir);
        let path = run.path().unwrap().to_path_buf();
        (run, path, campaign)
    }
    /// The run saves after every change, so 100 steps must not make the file many times
    /// larger. Run with `--nocapture` for the size and the save time.
    #[test]
    fn a_full_undo_adds_less_to_the_run_file_than_the_run_itself() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, path, campaign) = long_fight(dir.path());
        let with_steps = fs::read(&path).unwrap().len();
        let time = |run: &mut Run| {
            let start = Instant::now();
            for _ in 0..20 {
                run.fight.dirty = true;
                run.save().unwrap();
            }
            start.elapsed() / 20
        };
        let save_with = time(&mut run);
        let reopened = Run::open(&path, campaign).unwrap();
        assert_same_undo(&run, &reopened);
        // The same run as it was saved before this change: its state, and no steps.
        run.fight.history.clear();
        let save_without = time(&mut run);
        let without = fs::read(&path).unwrap().len();
        eprintln!(
            "20 participants, 100 steps: {without} bytes and {save_without:?} a save with no \
             steps; {with_steps} bytes and {save_with:?} a save with them"
        );
        assert!(
            with_steps - without < without / 4,
            "100 steps add {} bytes to a run of {without} bytes",
            with_steps - without
        );
    }
    /// Every way a step enters the stack keeps the limit, so that the file never holds more
    /// steps than a reopen reads.
    #[test]
    fn the_undo_stack_keeps_its_limit_for_a_sync_choice_and_a_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, path, campaign) = long_fight(dir.path());
        let oldest = run.fight.history[1].label.clone();
        // The DM takes the sheet's value in the sync panel: a step that the panel makes.
        let before = run.fight.state.clone();
        run.fight.state.participants[0].set_hp(Some(1));
        run.reconcile_sync_history(&before, &[], &[0]);
        assert_eq!(run.fight.history.len(), undo::LIMIT);
        assert_eq!(run.fight.history[0].label, oldest, "the oldest step went");
        assert!(run.undo_label().starts_with("Undo: D&D Beyond HP for "));
        let mut reopened = close_and_reopen(&mut run, campaign);
        assert_same_undo(&run, &reopened);
        // The reopened run's Undo writes the file; the cases below read it as `run` saved it.
        let saved = fs::read(&path).unwrap();
        reopened.undo();
        assert_eq!(
            reopened.fight.state.participants[0].hp(),
            before.participants[0].hp()
        );
        fs::write(&path, saved).unwrap();

        // A Setup with a full stack, resumed after a long rest: the rest's step is one more.
        let mut setup = self::run();
        for step in 0..undo::LIMIT {
            setup.play(Command::Initiative(step % 3, Some(step as i64)));
        }
        assert_eq!(setup.fight.history.len(), undo::LIMIT);
        let newest = setup.undo_label();
        setup.rest_saved_setup(1);
        assert_eq!(setup.fight.history.len(), undo::LIMIT);
        assert_eq!(
            setup.undo_label(),
            newest,
            "the rest's fill is no Undo step"
        );
        let other = stored(&mut setup, dir.path());
        let reopened = close_and_reopen(&mut setup, other);
        assert_same_undo(&setup, &reopened);

        // A file with one step too many, as another program can leave it: the newest are read.
        // The extra step is not a step at all, so that decoding it would lose every step.
        with_undo_field(&path, |saved| {
            let steps = saved["undo"]["steps"].as_array_mut().unwrap();
            steps.insert(0, serde_json::json!({"this": "is not a step"}));
            assert_eq!(steps.len(), undo::LIMIT + 1);
        });
        let reopened = Run::open(&path, campaign).unwrap();
        assert!(
            !reopened.fight.undo_unread,
            "the step over the limit is never decoded"
        );
        assert_same_undo(&run, &reopened);
    }
    /// Steps that would make the file too large for a reopen stay out of the file, oldest
    /// first. Steps that would take too much memory are not read, oldest first.
    #[test]
    fn the_newest_steps_are_kept_when_all_of_them_do_not_fit() {
        let newest = |run: &Run, reopened: &Run| {
            let kept = reopened.fight.history.len();
            assert!(kept > 0 && kept < run.fight.history.len(), "{kept} steps");
            let from = run.fight.history.len() - kept;
            assert_eq!(step_labels(reopened), step_labels(run)[from..]);
            for (kept, read) in run.fight.history[from..]
                .iter()
                .zip(&reopened.fight.history)
            {
                assert_eq!(
                    serde_json::to_value(&read.before).unwrap(),
                    serde_json::to_value(&kept.before).unwrap()
                );
            }
        };
        // Long notes on one row: each step that changes the row saves the row's words.
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        run.fight.state.participants[0].notes = "word ".repeat(8 * 1024);
        for step in 0..60 {
            run.play(Command::Health(0, Some(1 + step % 2), Some(20)));
        }
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        newest(&run, &reopened);
        assert!(fs::metadata(run.path().unwrap()).unwrap().len() < 2 * 1024 * 1024);

        // A long log line: every state read from the file holds the log again.
        let dir = tempfile::tempdir().unwrap();
        let mut run = self::run();
        begin(&mut run);
        run.fight.state.log.push("line ".repeat(800 * 1024));
        for _ in 0..12 {
            run.play(Command::Next);
        }
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        newest(&run, &reopened);
        // The states that are kept fit the budget: no state goes in after its weight says no.
        let held: usize = reopened
            .fight
            .history
            .iter()
            .flat_map(|step| &step.before.log)
            .map(String::len)
            .sum();
        assert!(held <= UNDO_MEMORY_BYTES, "{held} bytes of log lines");
        // The first step that does not fit is never built: its state would break the budget
        // before it could be weighed. Here that step gives a state that no run can have, so
        // building it would lose every step. The same holds for decoding: a step whose text
        // alone is too long is passed over, though here it is not a step at all.
        let path = run.path().unwrap().to_path_buf();
        let kept = reopened.fight.history.len();
        let first_out = run.fight.history.len() - kept - 1;
        with_undo_field(&path, |saved| {
            saved["undo"]["steps"][first_out]["cursor"] = 99.into();
        });
        let again = Run::open(&path, campaign).unwrap();
        assert!(
            !again.fight.undo_unread,
            "a state over the budget is never built"
        );
        assert_eq!(again.fight.history.len(), kept);
        with_undo_field(&path, |saved| {
            saved["undo"]["steps"][first_out] = "x".repeat(1024 * 1024).into();
        });
        let again = Run::open(&path, campaign).unwrap();
        assert!(
            !again.fight.undo_unread,
            "text over the budget is never decoded"
        );
        assert_eq!(again.fight.history.len(), kept);

        // Long text in a row's starting values, which no step changes: each state read from
        // the file holds its own copy, and the budget counts it.
        let dir = tempfile::tempdir().unwrap();
        let mut run = self::run();
        run.fight.state.participants[0]
            .initial
            .insert("notes".into(), "x".repeat(512 * 1024).into());
        begin(&mut run);
        for _ in 0..96 {
            run.play(Command::Next);
        }
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        newest(&run, &reopened);
        let copies: usize = reopened
            .fight
            .history
            .iter()
            .map(|step| {
                step.before.participants[0].initial["notes"]
                    .as_str()
                    .unwrap()
                    .len()
            })
            .sum();
        assert!(copies <= UNDO_MEMORY_BYTES, "{copies} bytes of one value");

        // Many short values: a list that is small as text and large in memory. The budget
        // counts a slot for each item, and not the item's few bytes of text.
        let dir = tempfile::tempdir().unwrap();
        let mut run = self::run();
        begin(&mut run);
        run.fight.state.participants[0].conditions = vec![Condition::Label(String::new()); 40_000];
        for _ in 0..12 {
            run.play(Command::Next);
        }
        let campaign = stored(&mut run, dir.path());
        assert!(fs::metadata(run.path().unwrap()).unwrap().len() < 1024 * 1024);
        let reopened = close_and_reopen(&mut run, campaign);
        newest(&run, &reopened);
        let slots = reopened.fight.history.len() * 40_000 * std::mem::size_of::<String>();
        assert!(slots <= UNDO_MEMORY_BYTES, "{slots} bytes of empty strings");
    }
    /// Rewrite the saved run's `undo` field, as another version of Splat would leave it.
    fn with_undo_field(path: &Path, change: impl FnOnce(&mut serde_json::Value)) {
        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(saved.get("undo").is_some(), "this version saves its steps");
        change(&mut saved);
        fs::write(path, serde_json::to_vec_pretty(&saved).unwrap()).unwrap();
    }
    fn saved_fight(dir: &Path) -> (Run, PathBuf, Uuid) {
        let mut run = started();
        run.play(Command::Damage(0, 5));
        let campaign = stored(&mut run, dir);
        let path = run.path().unwrap().to_path_buf();
        (run, path, campaign)
    }
    #[test]
    fn a_run_saved_before_undo_was_kept_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let (run, path, campaign) = saved_fight(dir.path());
        with_undo_field(&path, |saved| {
            saved.as_object_mut().unwrap().remove("undo");
        });
        let before = fs::read(&path).unwrap();
        let mut old = Run::open(&path, campaign).unwrap();
        assert_eq!(
            old.fight.state.participants[0].hp(),
            run.fight.state.participants[0].hp()
        );
        assert_eq!(old.fight.state.log, run.fight.state.log, "no line is added");
        assert!(old.fight.history.is_empty());
        assert_eq!(old.empty_undo_reason(), UNDO_NOT_KEPT);
        assert!(!old.fight.undo_unread && !old.needs_save());
        old.autosave();
        assert_eq!(fs::read(&path).unwrap(), before, "opening changes nothing");
        // Its first step is kept from then on, and its Undo gives back the file as it was,
        // without `undo` (#1089); Redo gives back the step's save.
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
        let reopened = Run::open(&path, campaign).unwrap();
        assert_same_undo(&old, &reopened);
        // A field that a later version adds to a step is passed over, and the steps are read.
        with_undo_field(&path, |saved| {
            saved["undo"]["steps"][0]["future_field"] = true.into();
        });
        let mut later = Run::open(&path, campaign).unwrap();
        assert!(!later.fight.undo_unread);
        assert_same_undo(&old, &later);
        // A new step and its Undo give back the file with that field, whole (#1089).
        let future = fs::read(&path).unwrap();
        later.play(Command::Damage(0, 1));
        later.save().unwrap();
        later.undo();
        assert_eq!(
            fs::read(&path).unwrap(),
            future,
            "the whole file, the later version's field too"
        );
        // A step can change what a row has now. What a row is stays the run's: a file that
        // gives a saved row another side, name, AC, definition or starting values changes
        // none of them, and Undo still takes the step's damage back.
        with_undo_field(&path, |saved| {
            let other = saved["state"]["participants"][2]["definition"].clone();
            let step = &mut saved["undo"]["steps"][0];
            let row = step["rows"]
                .as_object_mut()
                .unwrap()
                .values_mut()
                .next()
                .unwrap();
            row["side"] = "party".into();
            row["name"] = "Someone else".into();
            row["armor_class"] = 30.into();
            row["definition"] = other;
            row["definition"]["name"] = "Dragon".into();
            row["initial"] = serde_json::json!({"hp": 1});
        });
        let mut changed = Run::open(&path, campaign).unwrap();
        assert!(!changed.fight.undo_unread);
        assert_same_undo(&old, &changed);
        while !changed.fight.history.is_empty() {
            changed.undo();
        }
        for (now, before) in changed
            .fight
            .state
            .participants
            .iter()
            .zip(&old.fight.state.participants)
        {
            assert_eq!(
                (&now.side, &now.name, now.armor_class, &now.definition.name),
                (
                    &before.side,
                    &before.name,
                    before.armor_class,
                    &before.definition.name
                )
            );
            assert_eq!(now.initial, before.initial);
        }
        // A file cut short does not open, and stays as it is.
        let whole = fs::read(&path).unwrap();
        assert!(Run::open(&path, campaign).is_ok());
        let cut = &whole[..whole.len() - 10];
        fs::write(&path, cut).unwrap();
        assert!(Run::open(&path, campaign).is_err());
        assert_eq!(fs::read(&path).unwrap(), cut);
        fs::write(&path, &whole).unwrap();
        // Only a row of an Undo step may leave its definition out. A run's own row may not.
        with_undo_field(&path, |saved| {
            let row = saved["state"]["participants"][0].as_object_mut().unwrap();
            assert!(row.remove("definition").is_some());
        });
        assert!(Run::open(&path, campaign).is_err());
        assert!(fight_summary(&path, campaign).is_err());
    }
    /// F2: a real run file that a version before effects saved, with its Undo steps: the
    /// plain campaign's run, as G7 kept it (`tests/fixtures/runs/`). It opens with its steps,
    /// and its words stay labels: nothing counts and nothing reminds.
    #[test]
    fn a_run_file_saved_before_effects_opens_with_its_steps_and_keeps_its_words() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/runs/679b1d94-eafc-8371-af01-5dabde386320.json");
        assert!(
            fs::read_to_string(&source)
                .unwrap()
                .contains("Bless 10 rounds"),
            "the plain campaign's run file"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(source.file_name().unwrap());
        fs::copy(&source, &path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let campaign: Uuid = saved["campaign"].as_str().unwrap().parse().unwrap();
        let steps = saved["undo"]["steps"].as_array().unwrap().len();
        let mut run = Run::open(&path, campaign).unwrap();
        assert!(!run.fight.undo_unread);
        assert_eq!(run.fight.history.len(), steps.min(undo::LIMIT));
        // The steps it read are written back as the file holds them, byte for byte.
        assert_eq!(
            file_bytes(run.saved_form(campaign)).unwrap(),
            fs::read(&source).unwrap(),
            "the run file as Splat writes it"
        );
        let row = |run: &Run, name: &str| {
            run.fight
                .state
                .participants
                .iter()
                .position(|p| p.name == name)
                .unwrap()
        };
        let bless = row(&run, "Brannoch Vale");
        assert_eq!(
            run.fight.state.participants[bless].conditions,
            vec![Condition::Label("Bless 10 rounds".into())]
        );
        // Each turn, the old words stay as they are, and no turn has a reminder.
        let before: Vec<_> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.conditions.clone())
            .collect();
        for _ in 0..run.fight.state.participants.len() {
            assert!(run.turn_reminders().is_none());
            run.play(Command::Next);
        }
        let after: Vec<_> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.conditions.clone())
            .collect();
        assert_eq!(after, before);
        // The file's own steps undo, and a save keeps an old label a string.
        while run.fight.history.len() > steps.min(undo::LIMIT) - 3 {
            run.undo();
        }
        run.fight.dirty = true;
        run.save().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("\"Bless 10 rounds\""),
            "a label stays a string"
        );
        assert!(
            !text.contains("\"rounds\":"),
            "no old words started to count"
        );
    }
    #[test]
    fn undo_steps_this_version_cannot_read_are_dropped_and_the_run_says_so_once() {
        type Break = fn(&mut serde_json::Value);
        let breaks: [(&str, Break); 8] = [
            ("another version", |saved| {
                saved["undo"]["version"] = 2.into()
            }),
            ("not steps at all", |saved| saved["undo"] = "later".into()),
            ("a row the state does not have", |saved| {
                let step = &mut saved["undo"]["steps"][0];
                let row = step["rows"]["0"].clone();
                step["rows"]["7"] = row;
            }),
            ("a log that does not fit", |saved| {
                saved["undo"]["steps"][0]["log"]["tail"] = 1000.into();
            }),
            ("a state that could not be saved", |saved| {
                saved["undo"]["steps"][0]["cursor"] = 9.into();
            }),
            // A row that a step lacks is one that arrived later, never one of the first roster.
            (
                "a step without a participant of the first roster",
                |saved| {
                    // The oldest step, so that no older step stands on the missing row.
                    let oldest = &mut saved["undo"]["steps"][0];
                    assert_eq!(oldest["count"], 3);
                    oldest["count"] = 2.into();
                    oldest["order"] = serde_json::json!([0, 1]);
                },
            ),
            // F2: a condition entry that this version does not know is not read as another.
            ("a condition this version cannot read", |saved| {
                let steps = saved["undo"]["steps"].as_array_mut().unwrap();
                let damage = steps.last_mut().unwrap();
                damage["rows"]["0"]["conditions"] =
                    serde_json::json!(["Poisoned", {"name": "Bless", "hours": 8}]);
            }),
            // A step changes a row, and never gives its place to another participant.
            ("a step for a participant the run does not have", |saved| {
                let steps = saved["undo"]["steps"].as_array_mut().unwrap();
                let damage = steps.last_mut().unwrap();
                assert_eq!(damage["rows"]["0"]["key"], "slot0");
                damage["rows"]["0"]["key"] = "gone-participant".into();
            }),
        ];
        for (what, change) in breaks {
            let dir = tempfile::tempdir().unwrap();
            let (run, path, campaign) = saved_fight(dir.path());
            with_undo_field(&path, change);
            let mut opened = Run::open(&path, campaign).unwrap_or_else(|e| panic!("{what}: {e}"));
            // The run itself is whole.
            assert_eq!(
                opened.fight.state.participants[0].hp(),
                run.fight.state.participants[0].hp(),
                "{what}"
            );
            assert_eq!(opened.current(), run.current(), "{what}");
            // Only the steps are gone, and the run says so: on screen, and in its log.
            assert!(opened.fight.history.is_empty(), "{what}");
            assert_eq!(opened.empty_undo_reason(), UNDO_UNREAD_REASON, "{what}");
            // AI3, FI2: the warning says the cause, so the header beside Undo does not repeat
            // it while the warning shows. Hover and the accessible name keep the full reason.
            assert_eq!(opened.empty_undo_words(), "Nothing to undo", "{what}");
            opened.fight.undo_unread = false;
            assert_eq!(opened.empty_undo_words(), UNDO_UNREAD_REASON, "{what}");
            let said = |run: &Run| {
                run.fight
                    .state
                    .log
                    .iter()
                    .filter(|l| *l == UNDO_UNREAD)
                    .count()
            };
            assert_eq!(said(&opened), 1, "{what}");
            // The next save leaves the unread steps out, so it is said once.
            opened.autosave();
            let mut again = Run::open(&path, campaign).unwrap();
            assert!(!again.fight.undo_unread, "{what}");
            assert_eq!(said(&again), 1, "{what}");
            assert_eq!(again.empty_undo_reason(), "Nothing to undo", "{what}");
            // Undo starts again from here.
            again.play(Command::Next);
            again.save().unwrap();
            assert_same_undo(&again, &Run::open(&path, campaign).unwrap());
        }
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
        let path = run.fight.storage.as_ref().unwrap().path.to_path_buf();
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
        let state = |run: &Run| serde_json::to_value(&run.fight.state).unwrap();
        let on_disk = |path: &Path| state(&Run::open(path, campaign).unwrap());
        // #1138: the concentration saves a row owes are saved with the run, oldest first.
        run.play(Command::Concentration(1, true));
        run.play(Command::Damage(1, 40));
        run.play(Command::Damage(1, 4));
        run.save().unwrap();
        let reopened = Run::open(&path, campaign).unwrap();
        assert_eq!(reopened.fight.state.participants[1].conc_saves(), [20, 10]);
        assert_eq!(
            reopened.conc_save_dc(1),
            Some(20),
            "a reopened fight keeps its saves"
        );
        // A step that rolls: its dice are part of what Redo puts back.
        run.play(Command::Condition(0, "Fire Breath recharge 5-6".into()));
        run.play(Command::Recharge(0, 1));
        run.fight.state.random = Random::controlled([5, 1]);
        run.play(Command::Recharge(0, 1));
        let rolled = state(&run);
        let label = run.undo_label();
        assert_eq!(run.redo_label(), None, "nothing undone yet");
        run.undo();
        assert_eq!(
            run.fight.state.participants[0].conditions[1],
            "Fire Breath spent"
        );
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
            matches!(run.fight.redo, Redo::None),
            "a new step drops what Redo held"
        );
        // A file that changed on disk refuses it, and nothing changes.
        run.undo();
        let mut other = Run::open(&path, campaign).unwrap();
        other.play(Command::Next);
        other.save().unwrap();
        let external = fs::read(&path).unwrap();
        let kept = state(&run);
        run.redo();
        assert_eq!(state(&run), kept);
        assert_eq!(fs::read(&path).unwrap(), external);
        assert_eq!(
            run.undo_refused
                .as_ref()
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
        fight.came_from(encounter);
        begin(&mut fight);
        fight
            .configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let path = fight.path().unwrap().to_path_buf();
        let splat_wrote = fs::read(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_slice(&splat_wrote).unwrap();
        value["synced_by"] = "a sync tool".into();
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
        // A reopened step has no bytes from before it, so its Undo writes the run; Redo puts
        // back the file as it held the step.
        fight.undo();
        assert_ne!(fs::read(&path).unwrap(), foreign);
        fight.redo();
        assert_eq!(
            fs::read(&path).unwrap(),
            foreign,
            "Redo puts back the file as it held the step"
        );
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
        // The memory cap, each copy counted once: past it the older step's bytes become
        // `Rebuilt::Memory`. Its Undo still works: the run as Splat serializes it, which
        // reopens as the run.
        fight.play(Command::Damage(0, 1));
        fight.save().unwrap();
        fight.play(Command::Damage(0, 1));
        fight.save().unwrap();
        fight.fight.bound_files(fs::read(&path).unwrap().len());
        let steps = &fight.fight.history[fight.fight.history.len() - 2..];
        assert!(
            matches!(steps[1].file.before, Before::Exact(_)),
            "the newest step keeps its bytes"
        );
        assert!(
            matches!(steps[0].file.before, Before::Rebuilt(Rebuilt::Memory)),
            "the older step's bytes go past the cap"
        );
        fight.undo();
        let newer_undone = fs::read(&path).unwrap();
        fight.undo();
        assert_ne!(fs::read(&path).unwrap(), newer_undone);
        assert_eq!(
            state(&Run::open(&path, campaign).unwrap()),
            state(&fight),
            "the evicted step's Undo writes the run"
        );
        assert!(!fight.needs_save());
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
        run.came_from(encounter);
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
        run.baseline_moved(Some(Bytes::New(compact.clone())));
        let roster = run.fight.state.participants.len();
        let ticket = |run: &Run| run.newest_step_result().unwrap().ticket_for_caller_test();

        // A sync changes the clean run file, then the tile adds a group: the add is written
        // first, so the changed file refuses it, with its reason, and neither the roster, the
        // Undo steps, the file nor the tile's result shows the group.
        let synced = b"{\"changed\": \"by a sync tool before the add\"}".to_vec();
        fs::write(&path, &synced).unwrap();
        let steps = run.fight.history.len();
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
            (run.fight.state.participants.len(), run.fight.history.len()),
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
        run.fight.disk_conflict = false;

        // Replay the same arrival with the same dice and participant keys through both controls.
        let reserve = guard_group("Reserve", 2);
        crate::hermetic::closed::repeatable_uuids(100);
        run.add_group(reserve.clone(), None);
        let panel = fs::read(&path).unwrap();
        run.undo();
        crate::hermetic::closed::repeatable_uuids(100);
        run.join_from_plan(reserve).unwrap();
        assert!(
            panel != compact && fs::read(&path).unwrap() == panel,
            "both controls write the same arrival before returning"
        );
        run.save().unwrap();
        assert_eq!(run.fight.state.participants.len(), roster + 2);
        let joined = ticket(&run);
        run.undo_plan_join(ticket(&run)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), compact);
        assert_eq!(run.fight.state.participants.len(), roster);
        assert!(
            run.fight.step_results.get_by(&joined).is_none(),
            "the ticket ended"
        );
        assert!(run.plan_join_result().is_none());
        assert!(!run.needs_save());

        run.join_from_plan(guard_group("Reserve", 2)).unwrap();
        run.save().unwrap();
        let outside = b"{\"changed\": \"by a sync tool\"}".to_vec();
        fs::write(&path, &outside).unwrap();
        let held = ticket(&run);
        assert_eq!(
            run.undo_plan_join(held).unwrap_err().words().as_str(),
            "Nothing was undone for add Reserve. The run file changed on disk. Choose how to \
             keep this run first."
        );
        assert_eq!(fs::read(&path).unwrap(), outside);
        assert_eq!(run.fight.state.participants.len(), roster + 2);
        assert!(run.plan_join_result().is_some());

        // (a) The DM keeps both files: Save as a new run writes this run to a new file. The
        // join ends, and its Undo puts nothing into the new file.
        run.save_as_new_run().unwrap();
        let new_path = run.path().unwrap().to_path_buf();
        assert_ne!(new_path, path);
        let new_file = fs::read(&new_path).unwrap();
        assert!(
            run.plan_join_result().is_none(),
            "another file ends the join"
        );
        let in_fight = run.fight.state.participants.len();
        run.undo_plan_join(ticket(&run)).unwrap();
        assert_eq!(fs::read(&new_path).unwrap(), new_file, "the new file stays");
        assert_eq!(fs::read(&path).unwrap(), outside, "and the changed one");
        assert_eq!(run.fight.state.participants.len(), in_fight);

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
        let in_fight = run.fight.state.participants.len();
        run.undo_plan_join(joined).unwrap();
        assert_eq!(
            fs::read(&new_path).unwrap(),
            revised,
            "the revised Prep stays"
        );
        assert_eq!(run.fight.state.participants.len(), in_fight);
        assert!(!run.needs_save());

        // (c) A change with no step of its own, not saved yet: Undo takes the group out and
        // that change stays. The file's bytes from before the add do not hold the change: the
        // change marks them `Rebuilt`, and the Undo writes the run as Splat serializes it
        // (#1089). A field that Splat does not write, which a sync tool put beside the Prep,
        // goes with them, as with any save of a change.
        let mut value: serde_json::Value = serde_json::from_slice(&revised).unwrap();
        value["synced_by"] = "a sync tool".into();
        let synced = serde_json::to_vec_pretty(&value).unwrap();
        fs::write(&new_path, &synced).unwrap();
        run.baseline_moved(Some(Bytes::New(synced)));
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        let joined = ticket(&run);
        assert!(run.follow_prep(encounter, "The ford is low now."));
        run.undo_plan_join(joined).unwrap();
        assert_eq!(
            run.fight.state.participants.len(),
            in_fight,
            "the group went"
        );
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
                .fight
                .state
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

        // (e) A full stack, saved: the add pushes out the oldest step. Its Undo gives back the
        // file from before the add, whole, and the step it pushed out: the run is the one
        // that file holds, and the file reopens with every step (#1089).
        while run.fight.history.len() < undo::LIMIT {
            run.play(Command::Next);
        }
        run.save().unwrap();
        // Bytes that Splat would not write itself: a serialized Undo would not give them back.
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(&new_path).unwrap()).unwrap();
        let full = serde_json::to_vec(&value).unwrap();
        fs::write(&new_path, &full).unwrap();
        run.baseline_moved(Some(Bytes::New(full.clone())));
        let oldest = run.fight.history[0].label.clone();
        run.join_from_plan(guard_group("Reserve", 1)).unwrap();
        assert_eq!(run.fight.history.len(), undo::LIMIT);
        assert_ne!(
            run.fight.history[0].label, oldest,
            "the add pushed out the oldest step"
        );
        run.undo_plan_join(ticket(&run)).unwrap();
        assert_eq!(
            fs::read(&new_path).unwrap(),
            full,
            "the whole file from before the add"
        );
        assert_eq!(
            run.fight.history[0].label, oldest,
            "the oldest step is back"
        );
        assert!(!run.needs_save());
        let reopened = Run::open(&new_path, campaign).unwrap();
        assert_eq!(reopened.fight.history.len(), undo::LIMIT);
        assert_same_undo(&run, &reopened);
    }
    #[test]
    fn a_changed_file_stops_saving_and_autosave_does_not_retry() {
        let (_dir, mut run, path, external, _) = run_with_changed_file();
        assert!(run.has_disk_conflict());
        // #1020: Undo checks the file before the roster. It refuses, says why in the run's
        // footer, and changes nothing: the step, the roster and the outside bytes stay.
        let state = serde_json::to_value(&run.fight.state).unwrap();
        let steps = run.fight.history.len();
        run.undo();
        assert_eq!(
            serde_json::to_value(&run.fight.state).unwrap(),
            state,
            "the roster is as it was"
        );
        assert_eq!(run.fight.history.len(), steps, "the step stays");
        assert_eq!(
            fs::read(&path).unwrap(),
            external,
            "the file keeps its bytes"
        );
        assert_eq!(
            run.undo_refused
                .as_ref()
                .map(|refusal| refusal.words())
                .unwrap()
                .as_str(),
            format!(
                "Nothing was undone for 5 damage to {}. The run file changed on disk. Choose \
                 how to keep this run first.",
                run.fight.state.participants[0].name
            )
        );
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert_eq!(fs::read(&path).unwrap(), external);
        assert!(run.needs_save());
        assert!(run.strip().not_saved);
    }
    #[test]
    fn keeping_this_run_replaces_the_changed_file_and_saving_works_again() {
        let (_dir, mut run, path, _, campaign) = run_with_changed_file();
        let hp = run.fight.state.participants[0].hp();
        run.keep_this_run().unwrap();
        assert!(!run.needs_save());
        assert!(!run.strip().not_saved);
        let replaced = Run::open(&path, campaign).unwrap();
        assert_eq!(replaced.fight.state.participants[0].hp(), hp);
        // The file now has this run's steps, and none of the run it replaced.
        assert_same_undo(&run, &replaced);
        assert!(!step_labels(&replaced).contains(&"next turn"));
        // A later change saves by itself, as it did before the conflict.
        run.play(Command::Damage(0, 1));
        run.autosave();
        assert!(!run.needs_save());
        assert_eq!(
            Run::open(&path, campaign).unwrap().fight.state.participants[0].hp(),
            hp.map(|hp| hp - 1)
        );
    }
    #[test]
    fn saving_as_a_new_run_keeps_both_files() {
        let (dir, mut run, path, external, campaign) = run_with_changed_file();
        let hp = run.fight.state.participants[0].hp();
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
        assert_eq!(story.events().len(), 1);
        assert_eq!(story.events()[0].run, Some(run.id));
        assert!(!run.has_disk_conflict());
        assert_eq!(fs::read(&path).unwrap(), external);
        let new_path = run.path().unwrap().to_path_buf();
        assert_ne!(new_path, path);
        assert_eq!(new_path.parent(), Some(dir.path()));
        let mut copy = Run::open(&new_path, campaign).unwrap();
        assert_eq!(copy.fight.state.participants[0].hp(), hp);
        // Each file keeps the steps of its own run.
        assert_same_undo(&run, &copy);
        let guard = copy.fight.state.participants[0].name.clone();
        assert_eq!(copy.undo_label(), format!("Undo: 5 damage to {guard}"));
        copy.undo();
        assert_eq!(copy.fight.state.participants[0].hp(), Some(17));
        let other = Run::open(&path, campaign).unwrap();
        assert_eq!(other.undo_label(), "Undo: next turn");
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
            run.fight.state.phase = phase.clone();
            run.configure_storage(Uuid::new_v4(), dir.path(), Initiative::default())
                .unwrap();
            run.fight.syncs.insert(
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
            run.fight.syncs.insert(0, sync);
            run.tick_sync(&StateContext::new(), test_session(), 1, Some("1"));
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
                run.fight.syncs.insert(0, sync);
                run.tick_sync(&StateContext::new(), test_session(), 1, Some("1"));
                run.fight.syncs.get_mut(&0).unwrap().simulate_lost_action();
                run.tick_sync(&StateContext::new(), test_session(), 1, Some("1"));
                assert!(
                    run.fight.syncs.get(&0).is_some_and(|s| s.failed_action()),
                    "the ended fight keeps the failed rest"
                );
                assert_eq!(run.close_block(), None);
                run.fight.syncs.get_mut(&0).unwrap().end_action_notice();
                run.tick_sync(&StateContext::new(), test_session(), 1, Some("1"));
                assert!(
                    !run.fight.syncs.contains_key(&0),
                    "the notice was dismissed"
                );
            }
            run.error = None;
            assert!(run.close_run(), "{phase:?}");
        }
    }
    pub(super) fn linked(run: &mut Run, index: usize, character: &str) {
        let mut definition = (*run.fight.state.participants[index].definition).clone();
        definition.fields.insert(
            "splat_external".into(),
            serde_yaml_ng::from_str(&format!(
                "{{provider: dndbeyond, campaign_id: '1', character_id: '{character}'}}"
            ))
            .unwrap(),
        );
        run.fight.state.participants[index].definition = std::sync::Arc::new(definition);
    }
    #[test]
    fn sync_party_starts_only_those_that_are_off_and_keeps_a_conflict() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "22");
        run.fight.syncs.insert(
            0,
            crate::combat_sync::CombatSync::simulated_conflict(11, 10, 1),
        );
        assert!(matches!(
            run.party_sync_plan(),
            PartySync::Start(ref start) if start == &vec![1]
        ));
        run.toggle_party_sync();
        assert!(run.fight.syncs[&1].enabled);
        assert_eq!(
            run.fight.syncs[&0].state(),
            crate::combat_sync::SyncState::Conflict,
            "the running sync keeps its conflict"
        );
    }
    #[test]
    fn a_run_that_keeps_the_party_synced_starts_by_itself_and_respects_a_stop() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "22");
        let (campaign, _) = remote_identity(&run.fight.state.participants[0]).unwrap();
        let ctx = StateContext::new();
        let session = || {
            let hour = std::time::Duration::from_secs(3600);
            Some(crate::auth::Session::for_test(hour, hour))
        };
        run.keep_party_synced();

        run.tick_sync(&ctx, None, 1, Some(&campaign));
        assert!(
            run.fight.syncs.is_empty(),
            "no connection, so nothing to start"
        );
        run.tick_sync(&ctx, session(), 1, Some("another campaign"));
        assert!(run.fight.syncs.is_empty(), "only this campaign's players");

        run.tick_sync(&ctx, session(), 1, Some(&campaign));
        assert_eq!(run.fight.syncs[&0].state(), SyncState::FirstRead);
        assert_eq!(run.fight.syncs[&1].state(), SyncState::FirstRead);
        assert!(!run.fight.syncs.contains_key(&2), "a creature has no sheet");

        // A lost connection comes back. Both linked sheets start with a fresh read.
        run.tick_sync(&ctx, None, 1, Some(&campaign));
        assert!(run.fight.syncs[&0].session_lost() && run.fight.syncs[&1].session_lost());
        run.tick_sync(&ctx, session(), 2, Some(&campaign));
        assert!(run.fight.syncs[&0].enabled && !run.fight.syncs[&0].session_lost());
        assert!(run.fight.syncs[&1].enabled && !run.fight.syncs[&1].session_lost());

        // A stop while disconnected still applies after reconnecting.
        run.tick_sync(&ctx, None, 2, Some(&campaign));
        run.toggle_party_sync();
        assert!(!run.keeps_party_synced());
        run.tick_sync(&ctx, session(), 3, Some(&campaign));
        assert!(!run.fight.syncs[&0].enabled && !run.fight.syncs[&1].enabled);
        run.toggle_party_sync();
        assert!(run.fight.syncs[&0].enabled && run.fight.syncs[&1].enabled);

        // A failed read for one player must not turn a group restart into
        // a restart for the other player only.
        run.fight.syncs.get_mut(&0).unwrap().error = Some("Could not read the sheet.".into());
        run.toggle_party_sync();
        assert!(!run.fight.syncs[&0].enabled && !run.fight.syncs[&1].enabled);
        run.toggle_party_sync();
        assert_eq!(run.fight.syncs[&0].state(), SyncState::FirstRead);
        assert_eq!(run.fight.syncs[&1].state(), SyncState::FirstRead);

        // Damage can precede even the first read. The run already owns it.
        let player = &mut run.fight.state.participants[0];
        player.started = Some(SheetShadow::of(player));
        let name = player.shown_name();
        run.play(Command::Damage(0, 2));
        run.toggle_party_sync();
        assert_eq!(run.stopping().unwrap().changes, [name]);
        run.answer_stop(false);
        assert!(run.keeps_party_synced());
    }
    fn test_session() -> Option<crate::auth::Session> {
        let hour = std::time::Duration::from_secs(3600);
        Some(crate::auth::Session::for_test(hour, hour))
    }
    #[test]
    fn a_saved_individual_stop_keeps_the_fight_off_until_sync_party() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        let mut first = run();
        linked(&mut first, 0, "11");
        linked(&mut first, 1, "22");
        let (remote, _) = remote_identity(&first.fight.state.participants[0]).unwrap();
        first
            .configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        first.keep_party_synced();
        let ctx = StateContext::new();
        first.tick_sync(&ctx, test_session(), 1, Some(&remote));
        first.save().unwrap();

        let path = first.path().unwrap().to_path_buf();
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        old["stopped_players"] = serde_json::json!([first.fight.state.participants[1].key]);
        fs::write(&path, serde_json::to_vec_pretty(&old).unwrap()).unwrap();
        let mut reopened = Run::open(&path, campaign).unwrap();
        reopened.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(!reopened.keeps_party_synced() && reopened.fight.syncs.is_empty());
        let mut reopened = close_and_reopen(&mut reopened, campaign);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(saved.get("stopped_players").is_none());
        assert_eq!(saved["keep_party_synced"], false);
        reopened.tick_sync(&ctx, test_session(), 2, Some(&remote));
        assert!(reopened.fight.syncs.is_empty());
        reopened.toggle_party_sync();
        assert_eq!(reopened.fight.syncs[&0].state(), SyncState::FirstRead);
        assert_eq!(reopened.fight.syncs[&1].state(), SyncState::FirstRead);
    }
    #[test]
    fn a_finished_run_keeps_its_results_and_undoing_the_end_syncs_again() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let (remote, _) = remote_identity(&run.fight.state.participants[0]).unwrap();
        run.keep_party_synced();
        let ctx = StateContext::new();
        run.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(run.fight.syncs[&0].enabled);

        run.play(Command::End("Won".into()));
        run.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(run.fight.syncs.is_empty(), "no read can change the result");

        run.undo();
        assert!(
            !run.ended(),
            "an ending made in this opening goes at once, as on main"
        );
        run.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(run.fight.syncs[&0].enabled);

        // Continue fight is the same for sync as Undo of the ending.
        run.play(Command::End("Won".into()));
        run.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(run.fight.syncs.is_empty());
        run.run_command(Command::Continue);
        run.tick_sync(&ctx, test_session(), 1, Some(&remote));
        assert!(run.fight.syncs[&0].enabled, "sync starts again by itself");
        assert!(
            run.fight.syncs[&0].conflict_keys().is_empty() && !run.pending_sync(),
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
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(reopened.undo_label(), "Undo: continue fight");
        reopened.undo();
        assert!(reopened.ended());
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 9));

        // The same with the Timeline, the plan row and the next fight's HP.
        the_fight_played_last_goes_on(Walk::Synced);
    }
    #[test]
    fn a_read_only_sheet_leaves_the_runs_value_alone_at_a_first_read() {
        use crate::combat_sync::CombatSync;
        let mut run = started();
        linked(&mut run, 0, "11");
        let (remote, _) = remote_identity(&run.fight.state.participants[0]).unwrap();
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
        run.fight.state.participants[0].combat_values = last.values().clone();
        run.fight.state.participants[0].set_hp(Some(10));
        let mut sync = CombatSync::default();
        sync.enabled = true;
        sync.simulate_sheet(11, 20, &sheet);
        run.fight.syncs.insert(0, sync);

        run.tick_sync(&StateContext::new(), test_session(), 1, Some(&remote));

        assert_eq!(run.fight.syncs[&0].state(), SyncState::ReadOnly);
        assert_eq!(run.fight.state.participants[0].hp(), Some(10));
        assert!(run.close_block().is_none());
        run.spend_inspiration(0);
        assert!(
            run.spent_inspiration
                .contains(&run.fight.state.participants[0].key)
        );
        assert_eq!(
            run.fight.syncs[&0].values()["inspiration"]["inspiration"],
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
    fn keeping_the_party_synced_is_saved_and_older_saves_load_with_it_off() {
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

        let text = fs::read_to_string(&path).unwrap();
        let mut older: serde_json::Value = serde_json::from_str(&text).unwrap();
        older.as_object_mut().unwrap().remove("keep_party_synced");
        fs::write(&path, serde_json::to_vec(&older).unwrap()).unwrap();
        assert!(!Run::open(&path, campaign).unwrap().keeps_party_synced());
    }
    #[test]
    fn a_session_that_ends_stops_each_sync_says_so_and_keeps_unsent_changes_counted() {
        use crate::combat_sync::CombatSync;
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "12");
        let name = run.fight.state.participants[0].name.clone();
        let (campaign, _) = remote_identity(&run.fight.state.participants[0]).unwrap();
        run.fight.syncs.insert(
            0,
            CombatSync::simulated_state(SyncState::Pending, 11, 10, 0),
        );
        run.stop_simulating_sync();
        assert!(run.close_block().is_some(), "on their way: wait for them");

        run.tick_sync(&StateContext::new(), None, 1, Some(&campaign));

        let sync = &run.fight.syncs[&0];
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
        run.fight.syncs.get_mut(&0).unwrap().start();
        assert!(!run.fight.syncs[&0].session_lost());
        assert!(!run.strip().sync_stopped);
    }
    /// A linked participant with sync on, showing a sheet with this much damage taken. Its
    /// maximum is the test creature's.
    fn matched_with_sheet(damage: i64) -> (Run, String, i64) {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        let name = run.fight.state.participants[0].name.clone();
        run.fight.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_sheet(&mut run, max, damage);
        run.notice = None;
        (run, name, max)
    }
    fn connected_tick(run: &mut Run) {
        let session = crate::auth::Session::for_test(
            std::time::Duration::from_secs(3600),
            std::time::Duration::from_secs(7200),
        );
        run.tick_sync(&StateContext::new(), Some(session), 1, Some("1"));
    }
    fn offline_tick(run: &mut Run) {
        run.tick_sync(&StateContext::new(), None, 1, Some("1"));
    }
    fn read_sheet(run: &mut Run, max: i64, damage: i64) {
        run.fight
            .syncs
            .get_mut(&0)
            .unwrap()
            .simulate_read(11, max, damage);
        connected_tick(run);
    }
    fn reconnect(run: &mut Run) {
        run.fight.syncs.get_mut(&0).unwrap().start();
        connected_tick(run);
    }
    #[test]
    fn a_change_made_during_a_stop_survives_reconnect_as_a_conflict() {
        let (mut run, name, max) = matched_with_sheet(5);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 5));
        offline_tick(&mut run);
        assert_eq!(run.sync_word(0), Some(SyncState::Stopped));
        run.play(Command::Damage(0, 4));
        offline_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        // Closing warns, and names who: the change has not gone anywhere.
        assert_eq!(run.stranded_names(), vec![name.clone()]);
        assert!(run.pending_sync());
        assert_eq!(run.pending_sync_names(), vec![name]);
        assert!(
            run.close_block().is_none(),
            "no session must not trap the run"
        );

        let undo = run.fight.history.len();
        reconnect(&mut run);
        assert_eq!(run.sync_word(0), Some(SyncState::FirstRead));
        read_sheet(&mut run, max, 5);

        // The DM's number stands, the choice is theirs, and nothing was blamed on the sheet.
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(run.sync_word(0), Some(SyncState::Conflict));
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["hp"]);
        assert_eq!(run.fight.syncs[&0].values()["hp"]["removedHitPoints"], 9);
        assert!(run.notice.is_none());
        assert_eq!(run.fight.history.len(), undo, "undo is kept");
        assert!(
            run.close_block().is_some(),
            "while it is open, closing waits"
        );
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
    }
    #[test]
    fn a_change_not_yet_sent_when_the_session_ends_is_kept_too() {
        let (mut run, name, max) = matched_with_sheet(5);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        assert_eq!(
            run.fight.state.participants[0].combat_values["hp"]["removedHitPoints"], 5,
            "what is saved as the match is what the sheet confirmed, never the unsent 9"
        );
        offline_tick(&mut run);
        assert_eq!(run.stranded_names(), vec![name]);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_run_keeps_its_encounter_and_says_how_it_stands() {
        let dir = tempfile::tempdir().unwrap();
        let (campaign, encounter) = (Uuid::new_v4(), Uuid::new_v4());
        let mut run = started_run_in(dir.path(), campaign);
        run.came_from(encounter);
        run.fight.dirty = true;
        run.save().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(saved[0].source, Some(encounter));
        assert_eq!(saved[0].standing, Standing::Unfinished);
        assert_eq!(saved[0].id, Some(run.id));
        assert!(saved[0].label.contains("Round 1 · Paused"));

        run.play(Command::End("Party won".into()));
        run.save().unwrap();
        let saved = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(saved[0].standing, Standing::Ended);
        assert!(saved[0].label.starts_with("Party won · Ended · Round 1"));
        assert_eq!(run.live_info().unwrap().standing, Standing::Ended);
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
        let name = run.fight.state.participants[0].name.clone();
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

        // R3: the file is gone but the system did not confirm the folder. That is a delete with
        // its Undo, and its message says the fault; it is never a refusal.
        fs::write(&path, &before).unwrap();
        let listed = Run::list(dir.path(), campaign).unwrap().runs;
        splat_campaign::file_batch::fail_folder_sync(true);
        let deleted = DeletedRun::delete(&listed[0]);
        splat_campaign::file_batch::fail_folder_sync(false);
        let deleted = deleted.expect("r3-unsynced-is-done");
        assert!(!path.exists(), "r3-gone");
        assert!(
            deleted.message().contains("the system did not confirm it"),
            "r3-said: {}",
            deleted.message()
        );
        deleted.restore().unwrap();
        assert_eq!(fs::read(&path).unwrap(), before, "r3-undo");
    }

    fn started_run_in(directory: &Path, campaign: Uuid) -> Run {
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
        run.fight.dirty = true;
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
        run.fight.syncs.entry(0).or_default().start();
        connected_tick(run);
        read_sheet(run, max, damage);
    }
    #[test]
    fn damage_before_the_first_read_is_kept_as_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        run.play(Command::Damage(0, 4));
        let hp = run.fight.state.participants[0].hp();
        // Sync party, with no match yet: the run's starting values are the comparison.
        let campaign = stored(&mut run, dir.path());
        let mut in_memory = close_and_reopen(&mut run, campaign);
        first_sync(&mut run, max, 0);
        assert_eq!(run.fight.state.participants[0].hp(), hp);
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["hp"]);
        // The same after a close and reopen, because the starting values are saved.
        first_sync(&mut in_memory, max, 0);
        assert_eq!(in_memory.fight.state.participants[0].hp(), hp);
        assert_eq!(in_memory.fight.syncs[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_first_sync_with_no_change_is_ordinary_and_names_what_it_replaced() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        let hp = run.fight.state.participants[0].hp().unwrap();
        first_sync(&mut run, max, 5);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 5));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
        let notice = run.notice.clone().unwrap();
        let change = format!("HP {hp} → {}", max - 5);
        assert!(notice.contains(&change), "{notice}");
        assert!(
            run.fight
                .state
                .log
                .iter()
                .any(|line| line.contains(&change))
        );
    }
    #[test]
    fn unsent_when_the_session_ends_then_closed_still_asks() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, name, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        offline_tick(&mut run);
        assert_eq!(run.stranded_names(), vec![name], "the dialog's promise");

        let mut reopened = close_and_reopen(&mut run, campaign);
        assert_eq!(
            reopened.fight.state.participants[0].combat_values["hp"]["removedHitPoints"],
            5
        );
        first_sync(&mut reopened, max, 5);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(reopened.fight.syncs[&0].conflict_keys(), vec!["hp"]);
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
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        assert!(run.close_block().is_none());
        assert_eq!(run.stranded_names(), vec![name]);

        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 5);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(reopened.fight.syncs[&0].conflict_keys(), vec!["hp"]);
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
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(reopened.fight.syncs[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn a_close_with_no_change_reads_as_usual_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 8);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 8));
        assert!(reopened.fight.syncs[&0].conflict_keys().is_empty());
    }
    /// A fight whose sheet confirmed the DM's 4 damage to the linked guard, with one more
    /// step for another guard, closed and opened again. Its saved steps are in the file.
    fn reopened_with_steps(dir: &Path) -> (Run, String, i64) {
        let (mut run, name, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 9);
        assert!(!run.pending_sync(), "the sheet has the 4 damage");
        run.play(Command::Damage(1, 2));
        let reopened = close_and_reopen(&mut run, campaign);
        assert_same_undo(&run, &reopened);
        (reopened, name, max)
    }
    #[test]
    fn a_sheet_change_while_the_run_was_closed_removes_that_characters_saved_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (mut reopened, name, max) = reopened_with_steps(dir.path());
        let other = reopened.fight.state.participants[1].name.clone();
        let own = format!("4 damage to {name}");
        assert!(step_labels(&reopened).contains(&own.as_str()));
        // The player took 3 more on the sheet while the run was closed.
        first_sync(&mut reopened, max, 12);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 12));
        assert!(
            !step_labels(&reopened).contains(&own.as_str()),
            "no saved step can put back a value the sheet replaced"
        );
        assert!(
            reopened
                .fight
                .state
                .log
                .iter()
                .any(|line| line.contains("removed Undo steps") && line.contains(&own))
        );
        // FJ1: the notice says the update took Undo steps away, not only the Log.
        let summary = reopened.notice_summary.clone().unwrap_or_default();
        assert!(
            summary.starts_with(&name)
                && summary.contains(" · ")
                && summary.contains(" Undo step")
                && summary.ends_with(" removed"),
            "{summary}"
        );
        assert_eq!(reopened.removed_steps, 0, "the notice took the count");
        // The other guard's step stays, and Undo of it leaves the sheet's value alone.
        assert_eq!(reopened.undo_label(), format!("Undo: 2 damage to {other}"));
        assert_eq!(reopened.fight.state.participants[1].temporary_hp, 1);
        reopened.undo();
        assert_eq!(reopened.fight.state.participants[1].temporary_hp, 3);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 12));
        while !reopened.fight.history.is_empty() {
            reopened.undo();
        }
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 12));
        // Must stay true: a later notice that removed nothing says nothing of Undo.
        reopened.note_sync_changes(&[format!("{name}: HP 1 → 2")], &[]);
        let later = reopened.notice_summary.clone().unwrap_or_default();
        assert!(
            later.starts_with(&name) && !later.contains("removed"),
            "{later}"
        );
    }
    #[test]
    fn undo_before_the_first_read_after_a_restart_is_a_conflict_and_not_a_silent_write() {
        let dir = tempfile::tempdir().unwrap();
        let (mut reopened, name, max) = reopened_with_steps(dir.path());
        reopened.undo();
        assert_eq!(reopened.undo_label(), format!("Undo: 4 damage to {name}"));
        reopened.undo();
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 5));
        // The sheet moved on to 12 damage. The run's older value is the DM's change now: it
        // stays in the run, nothing is sent, and the DM chooses.
        first_sync(&mut reopened, max, 12);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 5));
        assert_eq!(reopened.fight.syncs[&0].conflict_keys(), vec!["hp"]);
        assert_eq!(
            reopened.fight.state.participants[0].combat_values["hp"]["removedHitPoints"], 12,
            "what the sheet confirmed is its own value"
        );
    }
    /// A save from before starting values were kept. New fields are optional.
    fn as_older_save(path: &Path, combat_values: Option<serde_json::Value>) {
        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        for p in saved["state"]["participants"].as_array_mut().unwrap() {
            assert!(p.as_object_mut().unwrap().remove("started").is_some());
            if let Some(values) = &combat_values {
                p["combat_values"] = values.clone();
            }
        }
        fs::write(path, serde_json::to_vec(&saved).unwrap()).unwrap();
    }
    #[test]
    fn an_older_save_with_no_match_asks_rather_than_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        let campaign = stored(&mut run, dir.path());
        run.fight.dirty = true;
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        as_older_save(&path, None);
        let mut reopened = Run::open(&path, campaign).unwrap();
        let hp = reopened.fight.state.participants[0].hp();
        first_sync(&mut reopened, max, 3);
        assert_eq!(reopened.fight.state.participants[0].hp(), hp);
        assert!(
            reopened.fight.syncs[&0]
                .conflict_keys()
                .contains(&"hp".to_owned())
        );
    }
    /// An older save can hold unsent values as its match. A missing `started` says the save is
    /// that old, so every difference asks, and only this once.
    #[test]
    fn an_older_save_whose_match_equals_the_run_asks_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        run.play(Command::Condition(0, "Prone".into()));
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        let unsent = serde_json::json!({
            "hp": {"removedHitPoints": 4, "temporaryHitPoints": 0}
        });
        as_older_save(&path, Some(unsent));
        let mut reopened = Run::open(&path, campaign).unwrap();
        let hp = reopened.fight.state.participants[0].hp();
        first_sync(&mut reopened, max, 0);
        assert_eq!(reopened.fight.state.participants[0].hp(), hp);
        let conflicts = reopened.fight.syncs[&0].conflict_keys();
        assert!(conflicts.contains(&"hp".to_owned()));
        assert!(conflicts.contains(&"conditions".to_owned()));
        assert!(
            reopened.fight.state.participants[0].started.is_some(),
            "it asks only once"
        );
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
        run.fight.syncs.get_mut(&0).unwrap().use_remote("hp");
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 2));
        assert!(run.undo_label().contains("D&D Beyond"));
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(run.fight.syncs[&0].values()["hp"]["removedHitPoints"], 9);
        assert!(!run.undo_label().contains("D&D Beyond"));
        let cursor = run.fight.state.cursor;
        run.undo();
        assert_ne!(
            run.fight.state.cursor, cursor,
            "the prior turn step remains"
        );
    }
    #[test]
    fn a_sync_panel_choice_keeps_earlier_steps() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.play(Command::Next);
        connected_tick(&mut run);
        let count = run.fight.history.len();
        run.fight.syncs.get_mut(&0).unwrap().set_group(
            "hp",
            serde_json::json!({"removedHitPoints": 8, "temporaryHitPoints": 0}),
        );
        connected_tick(&mut run);
        assert_eq!(run.fight.history.len(), count + 1);
        assert!(run.undo_label().contains("D&D Beyond"));
        run.undo();
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 5));
    }
    #[test]
    fn a_named_step_undoes_as_before_with_sync_on() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        assert_eq!(
            run.undo_label(),
            format!("Undo: 4 damage to {}", run.fight.state.participants[0].name)
        );
        // The conditions come back in the sheet's order, which is no change.
        run.play(Command::Condition(0, "prone".into()));
        run.play(Command::Condition(0, "Blinded".into()));
        connected_tick(&mut run);
        connected_tick(&mut run);
        assert!(!run.fight.history.is_empty(), "the DM's own steps stay");
        run.undo();
        run.undo();
        run.undo();
        connected_tick(&mut run);
        // Named, chosen by the DM, and sent as an ordinary edit.
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 5));
        assert_eq!(run.fight.syncs[&0].values()["hp"]["removedHitPoints"], 5);
    }
    #[test]
    fn undo_after_a_stop_keeps_what_the_sheet_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut run, _, max) = matched_with_sheet(5);
        let campaign = stored(&mut run, dir.path());
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 9);
        assert_eq!(
            run.fight.state.participants[0].combat_values["hp"]["removedHitPoints"],
            9
        );
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        // Undo takes the step back from the run. The sheet still holds 9.
        run.undo();
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 5));
        assert_eq!(
            run.fight.state.participants[0].combat_values["hp"]["removedHitPoints"],
            9
        );
        let mut reopened = close_and_reopen(&mut run, campaign);
        first_sync(&mut reopened, max, 9);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(max - 5));
        assert!(
            reopened.fight.syncs[&0]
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
        run.fight
            .syncs
            .get_mut(&0)
            .unwrap()
            .simulate_sheet(11, max, sheet);
        connected_tick(run);
    }
    fn matched_with_conditions(conditions: &[u64]) -> (Run, i64) {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        run.fight.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_full_sheet(&mut run, max, &sheet(5, conditions));
        run.notice = None;
        (run, max)
    }
    #[track_caller]
    fn assert_condition_conflict(run: &Run, condition: &str, present: bool) {
        let conditions = &run.fight.state.participants[0].conditions;
        assert_eq!(
            conditions.iter().any(|c| c == condition),
            present,
            "{condition} in {conditions:?}"
        );
        let conflicts = run.fight.syncs[&0].conflict_keys();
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
        reopened.fight.syncs.entry(0).or_default().start();
        connected_tick(&mut reopened);
        read_full_sheet(&mut reopened, max, &sheet(5, &[]));
        assert_condition_conflict(&reopened, "Prone", true);
    }
    #[test]
    fn a_condition_recorded_before_the_first_read_is_kept_as_a_conflict() {
        let mut run = started();
        linked(&mut run, 0, "11");
        let max = run.fight.state.participants[0].max_hp.unwrap();
        run.play(Command::Condition(0, "Prone".into()));
        run.fight.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_full_sheet(&mut run, max, &sheet(0, &[]));
        assert_condition_conflict(&run, "Prone", true);
    }
    #[test]
    fn removing_a_condition_the_sheet_holds_is_kept_too() {
        let (mut run, max) = matched_with_conditions(&[11]);
        let held = run.fight.state.participants[0]
            .conditions
            .iter()
            .position(|c| c == "Poisoned")
            .unwrap();
        run.fight.syncs.get_mut(&0).unwrap().stop();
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
            run.fight
                .state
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
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Frightened", "Prone 7"]
        );
        let mut update = sheet(5, &[5]);
        update["temporaryHitPoints"] = 4.into();
        read_full_sheet(&mut run, max, &update);
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Frightened"]
        );
        let notice = run.notice.clone().unwrap();
        assert!(notice.contains("Prone, 7 rounds left removed"), "{notice}");
        assert!(
            run.fight
                .state
                .log
                .iter()
                .any(|line| line.contains("Prone, 7 rounds left removed"))
        );
        // A sheet that changes Exhaustion's level keeps its one entry and its time.
        run.fight.state.participants[0].conditions =
            vec![Condition::read("Exhaustion (2) 10 rounds")];
        let values = BTreeMap::from([("conditions".into(), serde_json::json!({"4": 3}))]);
        apply_sheet_values(&mut run.fight.state.participants[0], &values, None);
        assert_eq!(
            run.fight.state.participants[0].conditions,
            vec!["Exhaustion (3) 10"]
        );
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
        let p = &mut run.fight.state.participants[0];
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
        let name = run.fight.state.participants[0].name.clone();
        let campaign = stored(&mut run, dir.path());
        let mut slots = run.fight.syncs[&0].values()["slots"].clone();
        slots["level1"] = 2.into();
        run.fight
            .syncs
            .get_mut(&0)
            .unwrap()
            .set_group("slots", slots);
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
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["slots"]);
        assert_eq!(run.unsent_only_here_names(), [name], "an active conflict");
        assert_eq!(run.fight.syncs[&0].values()["slots"]["level1"], 2);
        // Losing write permission cannot turn a slot edit into a saved value.
        let mut read_only = sheet(5, &[]);
        read_only["canEdit"] = false.into();
        read_full_sheet(&mut run, max, &read_only);
        assert!(run.fight.syncs[&0].read_only());
        assert_eq!(run.fight.syncs[&0].values()["slots"]["level1"], 2);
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
            run.fight.state.order,
            vec![1, 2, 0],
            "setup keeps the order sorted"
        );
        run.play(Command::Presence(0, false));
        run.play(Command::Begin);
        // Last in the order, and no turn is theirs while they are away.
        assert_eq!(run.fight.state.order, vec![1, 2, 0]);
        assert_eq!(run.current(), Some(1));
        run.play(Command::Next);
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        assert_eq!(run.fight.state.round, 2);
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
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains("no initiative")
        );
        // A run in this state saves and opens.
        let campaign = stored(&mut run, dir.path());
        let mut run = close_and_reopen(&mut run, campaign);
        assert_eq!(run.fight.state.participants[0].initiative, None);
        // Their turn comes last, with no ruling on where they should be.
        run.play(Command::Next);
        assert_eq!(run.current(), Some(0));
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        // The DM sets it: they take their place, and the current turn stays current.
        run.play(Command::Initiative(0, Some(12)));
        assert_eq!(run.fight.state.order, vec![1, 0, 2]);
        assert_eq!(run.current(), Some(1));
        // Once only, and a named step.
        assert!(run.apply(Command::Initiative(0, None)).is_err());
        assert!(run.undo_label().contains("initiative"));
        run.undo();
        assert_eq!(run.fight.state.order, vec![1, 2, 0]);
        assert_eq!(run.fight.state.participants[0].initiative, None);
    }
    #[test]
    fn a_maximum_the_sheet_decides_is_refused_with_the_reason_not_replaced() {
        let (mut run, _, max) = matched_with_sheet(5);
        let hp = run.fight.state.participants[0].hp();
        let refused = run
            .apply(Command::Health(0, hp, Some(max + 8)))
            .unwrap_err();
        assert_eq!(refused, MAX_FROM_SHEET);
        assert_eq!(run.fight.state.participants[0].max_hp, Some(max));
        // Current HP can still be corrected, and it goes out as an edit.
        run.play(Command::Health(0, Some(max - 7), Some(max)));
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 7));
        assert_eq!(run.fight.syncs[&0].values()["hp"]["removedHitPoints"], 7);
        // In Setup, a creature's HP choice reaches a row whose sheet decides its maximum: the
        // menu's reason and the step's refusal are the same, and no row changes.
        let mut run = super::tests::run();
        linked(&mut run, 0, "11");
        run.fight.state.participants[0].npc = true;
        run.fight.syncs.entry(0).or_default().start();
        connected_tick(&mut run);
        read_sheet(&mut run, 30, 0);
        let rows = |run: &Run| {
            run.fight
                .state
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
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Health(0, Some(max + 3), Some(max + 8)));
        connected_tick(&mut run);
        assert_eq!(
            run.fight.state.participants[0].max_hp,
            Some(max + 8),
            "kept while off"
        );
        reconnect(&mut run);
        read_sheet(&mut run, max, 0);
        // The sheet cannot hold it, so nothing is sent: it stands, and the words say what went.
        assert_eq!(run.fight.state.participants[0].max_hp, Some(max));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
        assert_eq!(run.fight.syncs[&0].values()["hp"]["removedHitPoints"], 0);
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
            run.fight
                .state
                .log
                .iter()
                .any(|line| line.contains("maximum HP"))
        );
    }
    #[test]
    fn a_change_to_the_maximum_alone_still_says_so() {
        let (mut run, _, max) = matched_with_sheet(0);
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Health(0, Some(max), Some(max + 8)));
        let correction = run.undo_label();
        connected_tick(&mut run);
        reconnect(&mut run);
        read_sheet(&mut run, max, 0);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max));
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
        while !run.fight.history.is_empty() {
            run.undo();
            assert_eq!(run.fight.state.participants[0].max_hp, Some(max));
        }
    }
    #[test]
    fn hp_above_the_sheets_maximum_never_sends_a_negative_value() {
        let (mut run, _, max) = matched_with_sheet(5);
        connected_tick(&mut run);
        // However it got there: an older step, for one.
        run.fight.state.participants[0].set_hp(Some(max + 3));
        connected_tick(&mut run);
        let removed = run.fight.syncs[&0].values()["hp"]["removedHitPoints"]
            .as_i64()
            .unwrap();
        assert_eq!(removed, 0);
        // And not in a conflict held at a first read.
        let (mut run, _, max) = matched_with_sheet(5);
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.fight.state.participants[0].set_hp(Some(max + 3));
        run.fight.state.participants[0].max_hp = Some(max + 3);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        for group in run.fight.syncs[&0].values().values() {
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
        assert!(
            run.fight.undo_stopped,
            "plain Undo gives this reason on hover"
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
        run.fight.syncs.get_mut(&0).unwrap().keep_local("hp");
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
        assert!(
            run.fight.syncs[&0].dirty(),
            "it still has to go to the sheet"
        );
        assert_eq!(run.sync_word(0), Some(SyncState::Pending));

        // Use D&D Beyond values: the sheet's number replaces it, because the DM said so.
        let (mut run, _, max) = matched_with_sheet(5);
        damage_during_disconnect(&mut run, 4);
        read_sheet(&mut run, max, 2);
        run.fight.syncs.get_mut(&0).unwrap().use_remote("hp");
        connected_tick(&mut run);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 2));
        assert!(!run.fight.syncs[&0].dirty());
    }
    #[test]
    fn with_no_change_since_the_last_match_the_first_read_is_ordinary() {
        let (mut run, _, max) = matched_with_sheet(5);
        offline_tick(&mut run);
        assert!(run.stranded_names().is_empty(), "nothing to warn about");
        reconnect(&mut run);
        read_sheet(&mut run, max, 8);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 8));
        assert_ne!(run.sync_word(0), Some(SyncState::Conflict));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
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
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
    }
    #[test]
    fn a_change_made_after_stopping_sync_by_hand_is_kept_too() {
        let (mut run, _, max) = matched_with_sheet(5);
        run.fight.syncs.get_mut(&0).unwrap().stop();
        connected_tick(&mut run);
        run.play(Command::Damage(0, 4));
        connected_tick(&mut run);
        reconnect(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["hp"]);
    }
    #[test]
    fn after_a_restart_a_change_since_the_saved_values_is_kept() {
        let (mut run, _, max) = matched_with_sheet(5);
        let values = run.fight.state.participants[0].combat_values.clone();
        assert!(!values.is_empty(), "the run saves what it last matched");
        // As a saved run comes back: no sync yet, and it waits for a session.
        run.fight.syncs.clear();
        run.keep_party_synced();
        offline_tick(&mut run);
        run.play(Command::Damage(0, 4));
        offline_tick(&mut run);
        connected_tick(&mut run);
        read_sheet(&mut run, max, 5);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 9));
        assert_eq!(run.fight.syncs[&0].conflict_keys(), vec!["hp"]);

        // No change while it was away: the read is the ordinary one.
        let (mut run, _, max) = matched_with_sheet(5);
        run.fight.syncs.clear();
        run.keep_party_synced();
        connected_tick(&mut run);
        read_sheet(&mut run, max, 8);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 8));
        assert!(run.fight.syncs[&0].conflict_keys().is_empty());
    }
    #[test]
    fn a_sync_stopped_as_a_duplicate_does_not_hide_stop_sync() {
        let mut run = started();
        linked(&mut run, 0, "11");
        linked(&mut run, 1, "11");
        let mut on = crate::combat_sync::CombatSync::default();
        on.start();
        run.fight.syncs.insert(0, on);
        let mut stopped = crate::combat_sync::CombatSync::default();
        stopped.error = Some("Another participant is already syncing this character.".into());
        run.fight.syncs.insert(1, stopped);
        assert!(matches!(
            run.party_sync_plan(),
            PartySync::Stop(ref stop) if stop == &vec![0]
        ));
    }
    #[test]
    fn shared_rolls_are_quiet_but_an_independent_equal_total_needs_a_ruling() {
        let mut run = run();
        run.fight.state.participants[0].npc = false;
        run.play(Command::Initiative(0, Some(19)));
        run.fight.state.random = Random::controlled([10]);
        run.play(Command::RollNpcs(Grouping::Identical));
        assert_eq!(run.tied_count(), 0);
        assert_eq!(
            run.fight.state.participants[1].shared_roll,
            run.fight.state.participants[2].shared_roll
        );
        let dir = tempfile::tempdir().unwrap();
        let campaign = Uuid::new_v4();
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        let mut reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(reopened.tied_count(), 0);
        reopened.play(Command::Initiative(0, Some(12)));
        assert_eq!(reopened.tied_count(), 3);
        reopened.play(Command::Initiative(1, Some(12)));
        assert!(reopened.fight.state.participants[1].shared_roll.is_none());
        reopened.undo();
        assert!(reopened.fight.state.participants[1].shared_roll.is_some());
    }

    #[test]
    fn an_open_run_reports_when_its_file_was_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = run();
        run.configure_storage(Uuid::new_v4(), dir.path(), Initiative::default())
            .unwrap();
        let info = run.live_info().unwrap();
        assert!(
            info.saved_at.is_some(),
            "the open row must have a save time"
        );
        assert!(info.label.contains("Saved just now"));
    }

    #[test]
    fn iter_3_b_legacy_recovery_copy_keeps_its_number_and_file() {
        let (dir, mut run, _, _, campaign) = run_with_changed_file();
        run.keep_this_run().unwrap();
        run.name = "Ambush · saved 03:00:00 (2)".into();
        run.fight.dirty = true;
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        let bytes = fs::read(&path).unwrap();
        let rows = Run::list(dir.path(), campaign).unwrap().runs;
        assert_eq!(rows[0].encounter, "Ambush");
        assert!(rows[0].label.starts_with("Copy 2 · "));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        run.save_as_new_run().unwrap();
        assert!(run.live_info().unwrap().label.starts_with("Copy 3 · "));
        assert_eq!(fs::read(path).unwrap(), bytes);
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
            let expected = format!(
                "exhaustion {old} → {new} on {}",
                run.fight.state.participants[0].name
            );
            assert_eq!(run.fight.describe_named(&command).0, expected);
            run.apply(command).unwrap();
            run.undo();
            assert_eq!(
                run.fight.state.participants[0].conditions,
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
        let mut run = run();
        run.fight.state.participants[0].npc = false;
        run.play(Command::Initiative(0, Some(19)));
        run.fight.state.random = Random::controlled([10, 7]);
        run.play(Command::RollNpcs(Grouping::Identical));
        assert_eq!(run.fight.state.participants[0].initiative, Some(19));
        assert_eq!(run.fight.state.participants[1].initiative, Some(12));
        assert_eq!(run.fight.state.participants[2].initiative, Some(12));
        run.undo();
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.fight.state.participants[1].initiative, Some(12));
        assert_eq!(run.fight.state.participants[2].initiative, Some(9));
        run.undo();
        run.play(Command::RollNpcs(Grouping::BySide));
        assert_eq!(run.fight.state.participants[2].initiative, Some(12));
        run.undo();
        run.fight.state.participants[1].initiative_group = Some("wave".into());
        run.fight.state.participants[2].initiative_group = Some("wave".into());
        run.play(Command::RollNpcs(Grouping::Explicit));
        assert_eq!(run.fight.state.participants[2].initiative, Some(12));
        // A creature group by its score: 10 + its bonus for every row of it, and Roll NPCs
        // keeps the score; by roll again, one roll for the group.
        let mut run = super::tests::run();
        run.fight.state.participants[0].npc = false;
        run.fight.state.participants[0].initiative = Some(19);
        run.fight.state.random = Random::controlled([3, 3, 3, 15]);
        run.play(Command::InitiativeBy(1, start::InitiativeBy::Score));
        let rows = |run: &Run| {
            run.fight
                .state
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
        run.fight.state.random = Random::controlled([1, 2, 3, 8, 8, 8]);
        run.play(Command::HpBy(1, start::HpBy::Rolled));
        let hp = |run: &Run| {
            run.fight.state.participants[1..]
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
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains("HP rolled from 3d8 + 7"),
            "{:?}",
            run.fight.state.log.last()
        );
        // A tag, kept with the run; a run file saved before tags and these choices reads as
        // a roll, the average and no tag.
        run.play(Command::Tag(1, "  red   base ".into()));
        assert_eq!(run.fight.state.participants[1].tag, "red base");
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
        let path = run.fight.storage.as_ref().unwrap().path.to_path_buf();
        let reopened = Run::open(&path, campaign).unwrap();
        assert_eq!(hp(&reopened), hp(&run), "the rolled HP stays rolled");
        assert_eq!(rows(&reopened), rows(&run), "the choices are saved");
        // A copy, so this run's own file stays its own: Roll NPCs keeps the saved score.
        let copy = path.with_file_name("Copy.json");
        fs::copy(&path, &copy).unwrap();
        let mut again = Run::open(&copy, campaign).unwrap();
        again.fight.state.random = Random::controlled([3, 3]);
        again.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(
            rows(&again)[1..],
            [score, score],
            "the saved score stays the score"
        );
        assert_eq!(
            reopened.fight.state.participants[1].tag, "red base",
            "the tag is saved"
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""hp_by": "rolled""#) && text.contains(r#""tag": "red base""#));
        // The same file as a run saved before these fields: none of them, anywhere.
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(fields) => {
                    for key in ["tag", "hp_by", "initiative_by"] {
                        fields.remove(key);
                    }
                    fields.values_mut().for_each(strip);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        let mut older: serde_json::Value = serde_json::from_str(&text).unwrap();
        strip(&mut older);
        let older_path = path.with_file_name("Older.json");
        fs::write(&older_path, serde_json::to_vec_pretty(&older).unwrap()).unwrap();
        let old =
            Run::open(&older_path, campaign).expect("a run file without the fields opens as today");
        let p = &old.fight.state.participants[1];
        assert_eq!(
            (p.tag.as_str(), p.hp_by, p.initiative_by),
            ("", start::HpBy::Average, start::InitiativeBy::Roll),
            "a run file without the fields reads as today"
        );
        // A value Splat does not know stops only that file, which stays as it is, and the
        // reason names the file, the participant, the field and the value.
        let mut typo: serde_json::Value = serde_json::from_str(&text).unwrap();
        typo["state"]["participants"][1]["initiative_by"] = "scroe".into();
        let typo_path = path.with_file_name("Scroe.json");
        let typo = serde_json::to_vec_pretty(&typo).unwrap();
        fs::write(&typo_path, &typo).unwrap();
        let why = Run::open(&typo_path, campaign).err().unwrap_or_default();
        let name = &run.fight.state.participants[1].name;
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
        run.fight.state.participants[0].npc = false;
        run.fight.state.random = Random::controlled([10, 7]);
        assert_eq!(run.fight.initiative.grouping, Grouping::Identical);
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.fight.state.participants[1].initiative, Some(12));
        assert_eq!(run.fight.state.participants[2].initiative, Some(9));
        assert_eq!(run.fight.initiative.grouping, Grouping::Identical);
        assert!(run.fight.state.log.last().unwrap().contains("Individually"));
    }
    #[test]
    fn initiative_groups_are_a_roll_choice_only_when_an_npc_has_a_group() {
        let mut run = run();
        assert!(!run.roll_choices().contains(&Grouping::Explicit));
        run.fight.state.participants[1].initiative_group = Some("wave".into());
        assert!(run.roll_choices().contains(&Grouping::Explicit));
        run.fight.state.participants[1].npc = false;
        assert!(!run.roll_choices().contains(&Grouping::Explicit));
    }
    #[test]
    fn one_amount_on_several_targets_is_one_step_and_half_rounds_down() {
        let mut run = started();
        run.fight
            .state
            .participants
            .iter_mut()
            .for_each(|p| p.temporary_hp = 0);
        let hp: Vec<_> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| p.hp())
            .collect();
        run.page.selected = 0;
        run.page.also.insert(1);
        run.page.halved.insert(1);
        let steps = run.fight.history.len();
        let lines = run.fight.state.log.len();
        run.apply(run.amount_command(5, super::dock::Act::Damage))
            .unwrap();
        assert_eq!(run.fight.history.len(), steps + 1);
        assert_eq!(run.fight.state.log.len(), lines + 2);
        assert_eq!(
            run.fight.state.participants[0].hp(),
            hp[0].map(|n| (n - 5).max(0))
        );
        assert_eq!(
            run.fight.state.participants[1].hp(),
            hp[1].map(|n| (n - 2).max(0))
        );
        assert_eq!(
            run.undo_label(),
            "Undo: 5 damage to 2 participants, half for 1"
        );
        run.undo();
        assert_eq!(run.fight.state.participants[0].hp(), hp[0]);
        assert_eq!(run.fight.state.participants[1].hp(), hp[1]);
        // Half is for a save. Healing goes to every target in full.
        run.page.also.insert(1);
        run.page.halved.insert(1);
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
        run.page.also.insert(1);
        run.page.halved.insert(1);
        run.next_turn();
        assert!(run.page.also.is_empty() && run.page.halved.is_empty());
        // Committing a turn also resets the keyboard without any page handler.
        run.step_key_row(-1);
        run.edit_amount("5".into());
        assert_eq!(run.keyboard_mark(), Some(0));
        run.apply(Command::Next).unwrap();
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
        run.page.selected = 1;
        run.page.also.insert(1);
        run.page.also.insert(0);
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
        (run.fight.state.order.clone(), run.current())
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
        assert_eq!((run.current(), run.fight.state.round), (Some(0), 2));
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
            run.fight.initiative.roster_ties = roster_ties;
            run.play(Command::Initiative(1, Some(20)));
            run.play(Command::Initiative(0, Some(20)));
            run.play(Command::Initiative(2, Some(10)));
            assert_eq!(
                run.fight.state.order[0], first,
                "preview the same winner as Begin"
            );
            let preview = run.fight.state.order.clone();
            run.play(Command::Begin);
            assert_eq!(run.current(), Some(first));
            assert_eq!(run.fight.state.order, preview);
        }
        for (roster_ties, order) in [(false, vec![0, 2, 1]), (true, vec![0, 1, 2])] {
            let mut run = run();
            run.fight.initiative.roster_ties = roster_ties;
            begin(&mut run);
            // The DM put the later roster row first in a tie of their own.
            run.fight.state.participants[1].initiative = Some(12);
            run.fight.state.order = vec![0, 2, 1];
            run.fight.state.participants[2].initiative = Some(12);
            run.play(Command::Initiative(2, Some(12)));
            assert_eq!(run.fight.state.order, order, "roster ties: {roster_ties}");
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
        assert_eq!(run.fight.state.round, 2);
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
        assert_eq!((run.current(), run.fight.state.round), (Some(0), 1));
        // To the top from the last place: it opens the next round.
        let mut run = self::run();
        begin(&mut run);
        run.play(Command::Next);
        run.play(Command::Next);
        run.play(Command::Initiative(2, Some(25)));
        run.play(Command::Next);
        assert_eq!(turns(&run), (vec![2, 0, 1], Some(2)));
        assert_eq!(run.fight.state.round, 2);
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
                (run.fight.state.round, run.current().unwrap())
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
        let at = run.fight.state.order[run.fight.state.cursor];
        run.play(Command::Presence(at, true));
        assert_eq!(run.current(), Some(at));
    }

    #[test]
    fn a_tie_out_of_roster_order_is_no_change_to_wait_for() {
        // An arrival moved within a tie, or a tie set by hand before the campaign chose
        // roster order. Each row still acts once a round.
        let mut run = started();
        run.fight.state.participants[2].initiative = Some(15);
        run.fight.state.order = vec![0, 2, 1];
        run.fight.initiative.roster_ties = true;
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
        assert_eq!(run.fight.state.order, vec![1, 0, 2]);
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
        assert_eq!((run.current(), run.fight.state.round), (Some(1), 1));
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
        let expected = Run::change_with_result(
            &run.fight.state,
            run.last_step().unwrap(),
            run.undo_target(),
        );
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        assert_same_undo(&run, &reopened);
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
        let line = format!("{}: HP 20 → 18", run.fight.state.participants[0].name);
        run.note_sync_changes(&[], std::slice::from_ref(&line));
        assert!(run.notice.is_none());
        assert!(run.notice_summary.is_none());
        assert!(run.fight.state.log.last().unwrap().contains(&line));
    }

    #[test]
    fn a_wrong_initiative_moves_its_row_and_the_turn_stays_with_one_step_back() {
        let mut run = started();
        let current = run.current().unwrap();
        let other = (0..run.fight.state.participants.len())
            .find(|index| *index != current)
            .unwrap();
        let order = run.fight.state.order.clone();
        run.play(Command::Initiative(other, Some(100)));
        assert_eq!(run.fight.state.order[0], other);
        assert_eq!(run.current(), Some(current));
        run.undo();
        assert_eq!(run.fight.state.order, order);
        assert!(run.apply(Command::Initiative(other, None)).is_err());
    }
    #[test]
    fn only_the_dm_moves_a_run_on_the_timeline() {
        let mut run = started();
        let fact = run.timeline_fact();
        // A sheet's change reaches the log with no step of the DM's.
        run.fight
            .state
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
        assert!(run.untouched_setup());
        run.ad_hoc.hp = "12x".into();
        assert!(
            !run.untouched_setup(),
            "an unsubmitted arrival needs this file"
        );
        run.ad_hoc.hp.clear();
        assert!(run.untouched_setup());
        run.fight.undo_stopped = true;
        assert!(!run.untouched_setup());
    }
    #[test]
    fn a_ctrl_click_on_the_selected_row_gives_the_selection_to_another_target() {
        let mut run = run();
        run.page.selected = 0;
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
        // An older save, or a run with no setup, has only words.
        run.setup_details = "Only words.".into();
        assert_eq!(run.prep(), ("Only words.", None));
        // iter-24-B AB1, FB1: Save encounter gives the run from that encounter its new words.
        // The setup and the combat state (damage, a condition, the round) stay; another
        // encounter's save changes nothing.
        run.setup_details = format!("Ash falls.\n\n{SETUP_HEADING}\n\n```yaml\nroster: []\n```");
        let encounter = Uuid::new_v4();
        run.came_from(encounter);
        begin(&mut run);
        run.play(Command::Damage(0, 3));
        run.play(Command::Condition(0, "Prone".into()));
        let state = (
            run.fight.state.participants[0].hp(),
            run.fight.state.participants[0].conditions.clone(),
            run.fight.state.round,
            run.fight.state.phase.clone(),
        );
        assert!(state.0.is_some() && state.1.contains(&Condition::from("Prone")));
        run.fight.dirty = false;
        assert!(!run.follow_prep(Uuid::new_v4(), "Other words."));
        assert_eq!(run.prep().0, "Ash falls.");
        assert!(!run.fight.dirty);
        assert!(run.follow_prep(encounter, "The bridge groans.\n"));
        let (prep, technical) = run.prep();
        assert_eq!(prep, "The bridge groans.");
        assert!(technical.unwrap().contains("roster: []"));
        assert!(
            run.fight.dirty,
            "the run file is written with the new words"
        );
        assert_eq!(
            (
                run.fight.state.participants[0].hp(),
                run.fight.state.participants[0].conditions.clone(),
                run.fight.state.round,
                run.fight.state.phase.clone(),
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
        setup.fight.state.participants[0].set_hp(Some(3));
        setup.fight.state.participants[0].temporary_hp = 2;
        let campaign = stored(&mut setup, folder.path());
        let mut resumed = close_and_reopen(&mut setup, campaign);
        resumed.rest_saved_setup(1);
        assert_eq!(
            resumed.fight.state.participants[0].hp(),
            resumed.fight.state.participants[0].max_hp
        );
        assert_eq!(resumed.fight.state.participants[0].temporary_hp, 0);
        // FM1: Splat made the fill, so it is no Undo step. `Use the saved HP` is the way back.
        assert_eq!(resumed.fight.history.len(), 0);
        assert_eq!(resumed.undo_label(), "Undo");
        assert_eq!(resumed.saved_hp(), SavedHp::Offered);
        assert_eq!(
            resumed.fight.state.log.last().unwrap(),
            "Party HP is full after the long rest."
        );
        resumed.use_saved_hp().unwrap();
        assert_eq!(
            (
                resumed.fight.state.participants[0].hp(),
                resumed.fight.state.participants[0].temporary_hp
            ),
            (Some(3), 2)
        );
        let mut reopened = close_and_reopen(&mut resumed, campaign);
        reopened.rest_saved_setup(1);
        assert_eq!(reopened.fight.state.participants[0].hp(), Some(3));
        reopened.rest_saved_setup(2);
        assert_eq!(
            reopened.fight.history.len(),
            1,
            "only Use the saved HP is a step"
        );
        // The rest came after that step, so its kept state has the rest's full HP too: Undo
        // of the older step does not take the rest away with it.
        assert_eq!(
            reopened.fight.history[0].before.participants[0].hp(),
            reopened.fight.state.participants[0].max_hp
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
        let first = |run: &Run| {
            (
                run.fight.state.participants[0].hp(),
                run.fight.state.participants[0].temporary_hp,
            )
        };
        assert_eq!(first(&reopened), (Some(3), 2));
        assert_eq!(reopened.saved_hp(), SavedHp::Used);
        reopened.undo();
        assert_eq!(
            first(&reopened),
            (reopened.fight.state.participants[0].max_hp, 0)
        );
        assert_eq!(reopened.saved_hp(), SavedHp::Offered);
        begin(&mut reopened);
        reopened.fight.state.participants[0].set_hp(Some(4));
        let mut combat = close_and_reopen(&mut reopened, campaign);
        let steps = combat.fight.history.len();
        assert_eq!(
            steps, 5,
            "Use the saved HP, and the four steps that began the fight"
        );
        combat.rest_saved_setup(3);
        assert_eq!(combat.fight.state.participants[0].hp(), Some(4));
        assert_eq!(
            combat.fight.history.len(),
            steps,
            "a rest is no step in combat"
        );
        let mut setup = run();
        linked(&mut setup, 0, "42");
        setup.fight.state.participants[0].set_hp(Some(3));
        setup.remember_rest(3);
        setup.rest_saved_setup(3);
        assert_eq!(setup.fight.state.participants[0].hp(), Some(3));
        // A hero at 0 HP with death saves: the rest's full HP clears them in the run and in
        // each kept state, so Undo of an older step does not bring them back.
        let mut down = run();
        linked(&mut down, 0, "42");
        down.fight.state.participants[0].set_hp(Some(0));
        down.fight.state.participants[0].successes = 1;
        down.fight.state.participants[0].failures = 2;
        down.play(Command::Initiative(1, Some(10)));
        down.rest_saved_setup(1);
        let saves = |p: &Participant| (p.hp(), p.successes, p.failures);
        let full = (down.fight.state.participants[0].max_hp, 0, 0);
        assert_eq!(saves(&down.fight.state.participants[0]), full);
        down.undo();
        assert_eq!(
            saves(&down.fight.state.participants[0]),
            full,
            "Undo keeps the rest"
        );
    }
    #[test]
    fn use_the_saved_hp_is_its_own_step_and_undo_gives_back_the_full_hp() {
        let folder = tempfile::tempdir().unwrap();
        let mut setup = run();
        linked(&mut setup, 0, "42");
        linked(&mut setup, 1, "43");
        setup.fight.state.participants[0].set_hp(Some(3));
        setup.fight.state.participants[0].temporary_hp = 2;
        setup.fight.state.participants[1].set_hp(Some(5));
        setup.fight.state.participants[1].temporary_hp = 0;
        // Slot 2 is not a hero: the rest does not touch it, and neither does the saved HP.
        setup.fight.state.participants[2].set_hp(Some(1));
        let campaign = stored(&mut setup, folder.path());
        let mut run = close_and_reopen(&mut setup, campaign);
        let max = run.fight.state.participants[0].max_hp;
        let hp = |run: &Run| {
            run.fight
                .state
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

        let before = run.fight.state.log.len();
        run.use_saved_hp().unwrap();
        assert_eq!(
            hp(&run),
            saved,
            "Use the saved HP puts back every hero's HP"
        );
        assert_eq!(
            run.fight
                .state
                .log
                .iter()
                .filter(|line| *line == SAVED_HP_USED)
                .count(),
            1,
            "The Log names the step once"
        );
        assert_eq!(
            run.fight.state.log[before], SAVED_HP_USED,
            "before each hero's line"
        );
        // A named step, so the rest's full HP is still one Undo away. The fill is no step.
        assert_eq!(run.fight.history.len(), 1);
        // FH4: one name for the step, in the header and in the message's Undo.
        assert_eq!(run.undo_label(), "Undo: use saved HP");
        assert_eq!(run.saved_hp(), SavedHp::Used);
        assert!(run.back_to_sheets().is_none());
        assert!(run.use_saved_hp().is_err(), "the press cannot repeat");

        // Review of PR 338 (P1): A's footer Undo is pressed in the frame in which the body adds
        // step B. The stack's Undo would take back B, so the press is refused: B's change
        // stays, A's HP stays, and A's line stays in its store.
        let a_step = run.newest_step_id().unwrap();
        let b_max = run.fight.state.participants[2].max_hp;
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
        assert_eq!(
            run.fight.state.participants[2].hp(),
            Some(2),
            "iter-28-R-P1: B's change stays"
        );
        assert_eq!(hp(&run)[..2], saved[..2], "iter-28-R-P1: A's HP stays");
        assert!(
            run.fight
                .step_results
                .get(&StepOwner {
                    run: run.fight.results_scope,
                    step: a_step,
                })
                .is_some(),
            "iter-28-R-P1: A's line stays"
        );
        run.undo();

        run.undo();
        assert_eq!(hp(&run), full, "Undo gives back the full HP");
        assert!(!run.fight.state.log.iter().any(|line| line == SAVED_HP_USED));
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
        assert_eq!(hero.started.as_ref().and_then(|s| s.hp), Some(7));

        let mut run = Run::new("Next".into(), vec![hero.clone()], String::new()).unwrap();
        run.note_carry(&rested, vec![(0, Some(11), 0)]);
        assert!(run.carry_missing().unwrap().contains("the shrine"));
        // iter-23-S FL3: full HP from a rest is not carried over, and `Last:` uses the rest's
        // own lower-case step words.
        assert_eq!(
            run.fight.state.log.last().map(String::as_str),
            Some(REST_LOG)
        );
        assert_eq!(run.fight.state.last_change.as_deref(), Some(REST_STEP));
        let mut after_fight = Run::new("Later".into(), vec![hero], String::new()).unwrap();
        after_fight.note_carry(&carry, vec![(0, Some(11), 0)]);
        assert_eq!(
            after_fight.fight.state.last_change.as_deref(),
            Some("party HP carried over from the bridge")
        );
        assert!(
            after_fight
                .fight
                .state
                .log
                .last()
                .unwrap()
                .contains("carried over")
        );
        let (from, back) = run.back_to_sheets().unwrap();
        assert_eq!(from, "the long rest");
        run.apply(back).unwrap();
        assert_eq!(run.fight.state.participants[0].hp(), Some(11));
        assert_eq!(run.undo_label(), "Undo: HP from the sheets");
        assert!(run.back_to_sheets().is_none());
        run.undo();
        assert_eq!(run.fight.state.participants[0].hp(), Some(41));

        // The hero joins a fight they were not in, late, from Arrivals: with the HP the session
        // carries, on the typed total, as one step that Undo takes back. A hero who is here is
        // not offered again, and one marked absent arrives by the same press.
        let definition = run.fight.state.participants[0].definition.clone();
        let mut late = super::tests::run();
        // A creature on the party's side holds a total that a late player never takes.
        late.fight.state.participants[1].side = "party".into();
        for at in 0..3 {
            late.play(Command::Initiative(at, Some(10)));
        }
        late.play(Command::Begin);
        late.play(Command::Next);
        let goblin = late.fight.state.participants[0].hp();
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
        late.member_joins(id, Some(&carry));
        assert_eq!(late.error, None);
        let hero = late.fight.state.participants.last().unwrap();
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
        let place = |run: &Run, row: usize| run.fight.state.order.iter().position(|i| *i == row);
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
        late.fight.state.participants[3].set_hp(Some(30));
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
        assert_eq!(late.fight.state.participants.len(), 4, "nor joins twice");
        late.play(Command::Presence(3, false));
        assert_eq!(offered(&late), [Some(3)], "absent, at their row");
        late.member_joins(id, None);
        assert!(late.fight.state.participants[3].present, "and arrives");
        for _ in 0..3 {
            late.undo();
        }
        assert_eq!(
            late.fight.state.participants.len(),
            3,
            "Undo takes the join back"
        );
        assert_eq!(offered(&late), [None]);
        late.undo();
        assert_eq!(
            late.fight.state.participants[0].hp(),
            goblin,
            "then Undo gives the goblin's HP back"
        );
        // A blank total, with initiative by side: the player rolls their own, never the
        // party side's total.
        late.fight.initiative.grouping = Grouping::BySide;
        late.member_joins(id, None);
        assert_eq!(late.error, None);
        let hero = late.fight.state.participants.last().unwrap();
        let line = late.fight.state.log.last().unwrap();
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
        assert_eq!(run.fight.history.len(), 1);
        assert_eq!(run.fight.state.participants[0].initiative, Some(15));
        run.save().unwrap();
        run.undo();
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "Undo gives back the file from before the first digit"
        );
        run.redo();
        assert_eq!(run.fight.state.participants[0].initiative, Some(15));
        run.play(Command::Initiative(1, Some(3)));
        assert_eq!(run.fight.history.len(), 2);
    }
    #[test]
    fn a_sheet_update_keeps_unrelated_steps_and_never_restores_old_sheet_values() {
        let (mut run, _, max) = matched_with_sheet(5);
        let earlier = run.fight.history.len();
        let unrelated_hp = run.fight.state.participants[1].hp();
        let unrelated_temp = run.fight.state.participants[1].temporary_hp;
        run.play(Command::Damage(1, 5));
        run.play(Command::Damage(0, 1));
        connected_tick(&mut run);
        read_sheet(&mut run, max, 6); // Acknowledge the local damage first.
        read_sheet(&mut run, max, 8);
        assert_eq!(
            run.fight.history.len(),
            earlier + 1,
            "the unrelated step stays and the character's own step is removed: {:?}; HP {:?}; conflicts {:?}",
            step_labels(&run),
            run.fight.state.participants[0].hp(),
            run.fight.syncs[&0].conflict_keys()
        );
        run.undo();
        assert_eq!(run.fight.state.participants[1].hp(), unrelated_hp);
        assert_eq!(run.fight.state.participants[1].temporary_hp, unrelated_temp);
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 8));
        assert!(
            run.fight
                .state
                .log
                .iter()
                .any(|line| line.contains("removed Undo steps"))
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
        let hp = run.fight.state.participants[1].hp();
        run.undo();
        assert_eq!(run.fight.state.participants[0].hp(), Some(max - 8));
        assert_eq!(run.fight.state.participants[1].hp(), hp);
        assert!(!run.fight.state.participants[2].notes.contains("Still here"));
        assert!(
            run.fight
                .state
                .log
                .iter()
                .any(|line| line.contains("removed Undo steps") && line.contains("damage"))
        );
    }
    #[test]
    fn next_up_skips_absent_and_dates_are_calendar_dates() {
        let mut run = started();
        assert_eq!(run.next_up(), Some(1));
        run.play(Command::Presence(1, false));
        assert_eq!(run.next_up(), Some(2));
        assert_eq!(calendar_date(0), "1970-01-01");
        assert_eq!(calendar_date(1_767_236_400), "2026-01-01");
    }
    #[test]
    fn failed_npc_roll_is_atomic_and_surprise_uses_disadvantage() {
        let mut run = run();
        run.fight.state.random = Random::controlled([18, 4, 10, 12]);
        run.fight.state.participants[0].initiative_mode = -1;
        run.fight.state.participants[2].initiative_bonus = None;
        assert!(run.apply(Command::RollNpcs(Grouping::Individual)).is_err());
        assert!(
            run.fight
                .state
                .participants
                .iter()
                .all(|p| p.initiative.is_none())
        );
        run.fight.state.participants[2].initiative_bonus = Some(2);
        run.play(Command::RollNpcs(Grouping::Individual));
        assert_eq!(run.fight.state.participants[0].initiative, Some(6));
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
        let before = run.fight.state.log.len();
        let result = run.roll_table(table(None)).unwrap();
        let line = result.line();
        assert!(
            line.starts_with("Rolled ") && line.contains(" on 1d6:") && line.ends_with("A potion"),
            "{line}"
        );
        assert_eq!(run.fight.state.log.len(), before + 1);
        run.undo();
        assert_eq!(run.fight.state.log.len(), before);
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
            run.fight.dirty = true;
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
        use crate::timeline::{Book, FILE, party_state, played_fight_summary};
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
                let max = run.fight.state.participants[0].max_hp.unwrap();
                first_sync(run, max, damage);
            } else {
                run.play(Command::Damage(0, damage));
            }
        };
        let fight = |book: &mut Book, name: &str, damage: i64| {
            let mut run = run();
            run.name = name.into();
            linked(&mut run, 0, "11");
            let mut hero = (*run.fight.state.participants[0].definition).clone();
            hero.id = HERO;
            run.fight.state.participants[0].definition = Arc::new(hero);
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
            assert_eq!(played_fight_summary(&said, open), plan);
            assert_eq!(said.played_order, place, "B keeps its place");
            assert_eq!(
                carried(book),
                (b.id, b.fight.state.participants[0].hp().unwrap()),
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
        // The app starts again with A open, as A was when the app closed. A's ending comes
        // from its file, so Undo of it goes by the rule, as Continue fight does, though no
        // answer was worked out before: A stays ended, and the next fight still starts from B.
        let mut older = Run::open(a.path().unwrap(), campaign).unwrap();
        assert!(older.undo_continues());
        older.undo();
        assert_eq!(
            older.page.wants_unend,
            Some(Unend::Undo),
            "the app answers it"
        );
        for (act, words) in [
            (Unend::Undo, "The ending of A was not undone."),
            (Unend::Continue, "A did not go on."),
        ] {
            older.unend(act, &mut book);
            assert!(older.ended(), "{act:?} of an older fight");
            assert_eq!(answer(&older), later(words), "{act:?}");
        }
        assert_eq!(
            older.undo_blocked(),
            Some(CONTINUE_LATER),
            "the view says why"
        );
        // Review of PR 666 (P2): the answer says the encounter was deleted only while it is. An
        // empty content index has no encounter for A's source; with none, it is there again.
        older.source = Some(Uuid::new_v4());
        older.content = Some(Arc::new(
            crate::lookup::ContentIndex::load(&[], None).unwrap(),
        ));
        older.unend(Unend::Continue, &mut book);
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
        older.source = None;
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
        // B's ending from its file is not taken back either, while the rest is later.
        let mut refused = Run::open(b.path().unwrap(), campaign).unwrap();
        refused.undo();
        refused.unend(Unend::Undo, &mut book);
        assert!(refused.ended());
        assert_eq!(answer(&refused), later("The ending of B was not undone."));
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
        b.unend(Unend::Continue, &mut book);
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
            let max = b.fight.state.participants[0].max_hp.unwrap();
            first_sync(&mut b, max, 12);
            assert_eq!(b.fight.state.participants[0].hp(), Some(max - 12));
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
        // Undo goes back through all of it: the ending, the round, and Continue fight.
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
        assert!(
            b.undo_continues(),
            "the first ending is the newest step again"
        );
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
        again.unend(Unend::Continue, &mut book);
        assert!(again.ended(), "the act must read the disk first");
        assert_eq!(answer(&again), later("B did not go on."));
        // The file changed under the note, so that copy cannot be sure which fight was played
        // last. The act refuses and keeps the note; the Timeline's save settles it.
        again.unend(Unend::Continue, &mut noted);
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
        noted.save();
        again.unend(Unend::Continue, &mut noted);
        assert!(again.ended());
        assert_eq!(answer(&again), later("B did not go on."));
        assert!(
            fs::read_to_string(&timeline)
                .unwrap()
                .contains("A note waiting to save")
        ); // #507: a Timeline.md Splat cannot read is an error, fixed on the Timeline page.
        fs::write(&timeline, "---\ntimeline_version: [broken\n---\n").unwrap();
        noted.reload();
        assert!(noted.unreadable().is_some());
        again.unend(Unend::Undo, &mut noted);
        assert!(again.ended());
        assert_eq!(
            answer(&again),
            Some((
                "The ending of B was not undone. Splat cannot read Timeline.md. Fix Timeline.md \
                 on the Timeline page first."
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
        run.fight.state.participants[1].changes = carries("Iron key; Roll gems");
        run.fight.state.participants[2].changes = carries("Silver comb; Roll gems; Roll gems");
        assert!(!run.fight.state.participants[1].stat_changes());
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
        assert!(run.fight.state.participants[1].loot_ready());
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
        let before = run.fight.state.log.len();
        // Roll all is one step. The standing creature's loot is rolled too, by its own Roll.
        run.play(Command::Loot(vec![
            roll(&loot::place("encounter", 1), 2),
            roll(&loot::place("slot1", 1), 1),
            roll_of(&loot::place("slot2", 1), 1, "Sapphire"),
        ]));
        assert_eq!(run.fight.state.log.len(), before + 4);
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
        assert_eq!(run.fight.state.loot[&loot::place("encounter", 1)].len(), 2);
        // The other line on the same table has no result of its own yet.
        assert!(!run.fight.state.loot.contains_key(&loot::place("encounter", 2)));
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
        assert!(run.fight.state.loot.is_empty());
        assert_eq!(run.fight.state.log.len(), before);
        assert!(run.ended());
        // Undo put the same loot back, but the old button is no longer current.
        run.roll_loot(&pending.ready);
        assert_eq!(
            run.error.take().as_deref(),
            Some("The fight changed. Choose the loot again.")
        );

        // The ending is the newest step again, so Undo is the one way on, also after a close.
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        // F7: what the saved run gives the session note, read from its file: the encounter's
        // loot and the downed guard's, as Copy loot words them. The guard has no XP that Splat
        // knows, so it is named, and no amount is counted for it; what stood is not counted.
        let path = run.path().unwrap();
        assert!(loot::rewards(path, campaign, Uuid::new_v4()).is_err());
        let rewards = loot::rewards(path, campaign, run.id()).unwrap();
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
                    run.fight.state.participants[1].name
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
        assert_same_undo(&run, &reopened);
        assert!(reopened.undo_continues());
        assert_eq!(reopened.undo_label(), "Undo: end fight");
        // After a loot roll, Undo names the roll, and Continue fight takes the ending away.
        let rolled = loot::place("encounter", 1);
        reopened.play(Command::Loot(vec![roll(&rolled, 2)]));
        assert!(!reopened.undo_continues());
        let ended = serde_json::to_value(&reopened.fight.state).unwrap();
        let turn = (reopened.fight.state.cursor, reopened.fight.state.round);
        // Another row is selected, as after a look at the final state.
        reopened.page.selected = 2;
        assert_ne!(reopened.fight.state.order[reopened.fight.state.cursor], 2);
        reopened.run_command(Command::Continue);
        assert!(reopened.error.is_none(), "{:?}", reopened.error);
        assert_eq!(reopened.fight.state.phase, Phase::Running);
        assert_eq!(
            (reopened.fight.state.cursor, reopened.fight.state.round),
            turn
        );
        assert_eq!(Some(reopened.page.selected), reopened.current());
        assert_eq!(reopened.undo_label(), "Undo: continue fight");
        assert_eq!(
            reopened.fight.state.loot[&rolled].len(),
            2,
            "its loot stays"
        );
        // The Encounters lists sort a run by this: unfinished again, so its encounter leaves
        // Ready, and ended again after Undo.
        let standing = |run: &Run| run.info(PathBuf::new(), None, true).standing;
        assert_eq!(standing(&reopened), Standing::Unfinished);
        assert!(
            reopened
                .fight
                .state
                .log
                .last()
                .unwrap()
                .starts_with("Fight continued.")
        );
        // Play goes on, and a second ending is an ending like the first.
        reopened.play(Command::Next);
        reopened.undo();
        // Undo of Continue fight gives the ended fight back whole, also after a close.
        let mut closed = close_and_reopen(&mut reopened, campaign);
        assert_same_undo(&reopened, &closed);
        closed.undo();
        assert_eq!(standing(&closed), Standing::Ended);
        assert_eq!(serde_json::to_value(&closed.fight.state).unwrap(), ended);
        assert_eq!(closed.undo_label(), "Undo: 2 loot rolls on gems");
        closed.run_command(Command::Continue);
        // The next ending starts from the outcome of the ending that went, also after the
        // continued fight is closed and opened again.
        assert_eq!(closed.outcome_before_continue(), Some("Won"));
        let mut closed = close_and_reopen(&mut closed, campaign);
        assert_eq!(closed.outcome_before_continue(), Some("Won"));
        closed.play(Command::End("Lost".into()));
        assert_eq!(
            closed.fight.state.phase,
            Phase::Ended {
                outcome: "Lost".into()
            }
        );
        assert!(closed.undo_continues());
        assert_eq!(closed.fight.state.loot[&rolled].len(), 2);
        // An ending with no outcome given leaves the field empty for the next one.
        closed.undo();
        closed.play(Command::End(String::new()));
        assert_eq!(
            closed.fight.state.log.last().unwrap(),
            &format!("Ended in round {}.", closed.fight.state.round)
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
        run.play(Command::AddGroup(group, Some(9)));
        let last_arrival_round = |run: &Run| {
            let last = run
                .fight
                .state
                .participants
                .last()
                .expect("a participant joined");
            last.added_from.as_ref().expect("arrival details").round
        };
        assert_eq!(last_arrival_round(&run), 1);
        assert!(run.arrivals_in_run().contains_key(&id));
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_same_undo(&run, &reopened);
        assert_eq!(run.arrivals_in_run(), reopened.arrivals_in_run());
        assert_eq!(last_arrival_round(&reopened), 1);
        // Each Undo writes the file: the restart's copy finds the file as it opened it.
        let saved = fs::read(run.path().unwrap()).unwrap();
        run.undo();
        assert!(!run.arrivals_in_run().contains_key(&id));
        fs::write(run.path().unwrap(), saved).unwrap();
        // The same Undo after a restart, and a group added again is a new one.
        reopened.undo();
        assert!(!reopened.arrivals_in_run().contains_key(&id));
        assert_eq!(reopened.fight.state.participants.len(), 3);
        reopened.play(Command::AddGroup(guard_group("Reserve", 2), None));
        let again = close_and_reopen(&mut reopened, campaign);
        assert_same_undo(&reopened, &again);
    }

    #[test]
    fn an_npc_joins_the_fight_under_their_own_name_and_undo_removes_them() {
        let mut run = run();
        let before = run.fight.state.participants.len();
        let mut npc = creature();
        npc.name = "Ashori Deepcut".into();
        let group = crate::world::npc_group(&npc, &creature(), "enemies");
        assert!(group.problem.is_none(), "{:?}", group.problem);
        run.add_group(group, Some(11));
        assert!(run.error.is_none(), "{:?}", run.error);
        let added = run.fight.state.participants.last().unwrap();
        assert_eq!(added.name, "Ashori Deepcut");
        assert_eq!(added.side, "enemies");
        assert_eq!(added.initiative, Some(11));
        assert_eq!(run.fight.state.participants.len(), before + 1);
        assert!(run.side_names().contains(&"enemies".to_owned()));
        let npc = run.fight.state.participants.last().unwrap();
        // Its row says `as Guard` and no change (`roster::parts`).
        assert!(npc.named_stat_block() && npc.definition.name == "Guard");
        assert!(npc.changes.is_none() || !npc.stat_changes());
        run.undo();
        assert_eq!(run.fight.state.participants.len(), before);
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
    #[test]
    fn group_summary_counts_members_and_changes() {
        let group = group_of(
            "Wave",
            "rivals",
            vec![(beast(), 3, changed("armor_class: {add: 1}"))],
        );
        assert_eq!(
            group.summary(),
            format!(
                "Rivals · 3 members · XP 0 · {}\u{a0}Changed · 3 × Beast",
                crate::design::icons::CHANGED
            )
        );
    }

    fn names(run: &Run, range: std::ops::Range<usize>) -> Vec<String> {
        run.fight.state.participants[range]
            .iter()
            .map(|p| p.name.clone())
            .collect()
    }
    #[test]
    fn a_group_added_in_setup_gets_fresh_keys_full_hp_and_one_roll() {
        let mut run = run();
        run.fight.state.random = Random::controlled([10]);
        run.play(Command::AddGroup(guard_group("Wave", 2), None));
        assert_eq!(run.fight.state.participants.len(), 5);
        // A group's name already names its rows; only a creature added by hand counts them.
        assert_eq!(run.undo_label(), "Undo: add Wave");
        // A run starts with a line in the DM's words, not the code's.
        assert_eq!(
            run.fight.state.log[0],
            "Fight prepared from the saved encounter."
        );
        let added = &run.fight.state.participants[3..];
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
            run.fight.state.participants[..3]
                .iter()
                .all(|p| p.key != added[0].key)
        );
        // Setup keeps the order sorted, with no total last.
        assert_eq!(run.fight.state.order[..2], [3, 4]);
        let log = run.fight.state.log.last().unwrap();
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
        assert_eq!(run.fight.state.order, vec![0, 1, 3, 4, 2]);
        assert_eq!(run.current(), Some(1), "the current turn stays current");
        assert_eq!(run.next_up(), Some(3), "they act this round");
        // A higher total is past this round's cursor: they wait for the next round.
        run.play(Command::AddGroup(guard_group("Earlier", 1), Some(18)));
        assert_eq!(run.fight.state.order, vec![0, 5, 1, 3, 4, 2]);
        assert_eq!(run.current(), Some(1));
        let seen: Vec<_> = (0..6)
            .map(|_| {
                run.play(Command::Next);
                (run.fight.state.round, run.current().unwrap())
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
        assert!(run.fight.state.log.last().unwrap().contains("Tied with"));
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains("at\u{a0}15, placed after."),
            "iter6-B-FT4: the tie uses a comma"
        );
        assert!(!run.undo_label().contains("placed after"));
        let after = vec![0, 1, 3, 4, 2];
        assert_eq!(run.fight.state.order, after);
        assert_eq!(run.next_up(), Some(3));
        let current = run.current();
        run.play(Command::MoveArrivalBefore(3, 1));
        // FH6: the move names the arrival as its `joined at` message does: the group.
        assert_eq!(
            run.undo_label(),
            format!(
                "Undo: move Tied before {}",
                run.fight.state.participants[1].name
            )
        );
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .starts_with("Tied moved before "),
            "iter-24-R-FH6: {:?}",
            run.fight.state.log.last()
        );
        assert_eq!(run.fight.state.order, vec![0, 3, 4, 1, 2]);
        assert_eq!(run.current(), current);
        run.undo();
        assert_eq!(run.fight.state.order, after);
        assert_eq!(run.current(), current);
        // Two groups with one name: the first member tells them apart.
        run.play(Command::AddGroup(guard_group("Tied", 2), Some(15)));
        let fifth = run.fight.state.participants[5].name.clone();
        run.play(Command::MoveArrivalBefore(5, 3));
        let moved = run.fight.state.log.last().unwrap().clone();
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
        let first = run.fight.state.participants.len() - 2;
        run.play(Command::MoveArrivalBefore(first, 1));
        let moved = run.fight.state.log.last().unwrap().clone();
        assert!(
            moved.starts_with("Ghost 1 and Ghost 2 moved before "),
            "iter-24-R-FH6-by-hand: {moved}"
        );
        run.undo();
        run.undo();
        // A group with one joining member is still the group, not that member.
        run.play(Command::AddGroup(guard_group("Lone", 1), Some(15)));
        let first = run.fight.state.participants.len() - 1;
        run.play(Command::MoveArrivalBefore(first, 1));
        let moved = run.fight.state.log.last().unwrap().clone();
        assert!(
            moved.starts_with("Lone moved before "),
            "iter-24-R-FH6-one-member: {moved}"
        );
    }

    #[test]
    fn sheet_notice_counts_characters_in_a_combined_update() {
        let mut run = run();
        let first = run.fight.state.participants[0].name.clone();
        let second = run.fight.state.participants[1].name.clone();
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
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains(&format!("{second} HP 20 → 10"))
        );
    }

    #[test]
    fn moving_an_arrival_before_a_shared_roll_keeps_both_blocks_and_waits() {
        let mut run = started();
        run.play(Command::AddGroup(guard_group("First wave", 2), Some(15)));
        run.play(Command::AddGroup(guard_group("Second wave", 2), Some(15)));
        assert_arrival_wraps(run.fight.state.log.last().unwrap());
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains("Tied with First wave")
        );
        // The last tied member used to split First wave when targeted.
        while run.current() != Some(3) {
            run.play(Command::Next);
        }
        let current = run.current();
        let order = run.fight.state.order.clone();
        run.play(Command::MoveArrivalBefore(5, 4));
        assert_arrival_wraps(run.fight.state.log.last().unwrap());
        assert_eq!(run.fight.state.order, vec![0, 1, 5, 6, 3, 4, 2]);
        assert_eq!(run.current(), current);
        assert!(run.fight.state.log.last().unwrap().contains(&format!(
            "moved before {} at\u{a0}15. It acts next round.",
            run.fight.state.participants[3].name
        )));
        run.undo();
        assert_eq!(run.fight.state.order, order);
        assert_eq!(run.current(), current);
    }

    #[test]
    fn the_same_group_can_be_added_twice_with_separate_creatures() {
        let mut run = started();
        let wave = guard_group("Wave", 2);
        run.fight.state.random = Random::controlled([3, 9]);
        run.play(Command::AddGroup(wave.clone(), None));
        run.play(Command::AddGroup(wave, None));
        assert_eq!(run.fight.state.participants.len(), 7);
        assert_eq!(
            names(&run, 3..7),
            vec!["Guard 4", "Guard 5", "Guard 6", "Guard 7"]
        );
        let keys: BTreeMap<_, _> = run
            .fight
            .state
            .participants
            .iter()
            .map(|p| (&p.key, ()))
            .collect();
        assert_eq!(keys.len(), 7, "every key is its own");
        assert_eq!(run.fight.state.participants[3].initiative, Some(5));
        assert_eq!(
            run.fight.state.participants[5].initiative,
            Some(11),
            "its own roll"
        );
        run.play(Command::Damage(3, 6));
        assert_eq!(
            run.fight.state.participants[3].hp(),
            Some(17),
            "3 temporary HP took some"
        );
        assert_eq!(run.fight.state.participants[5].hp(), Some(20), "its own HP");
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
    fn names_in_one_addition_never_match_each_other_and_huge_numbers_do_not_overflow() {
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
        run.play(Command::AddGroup(
            group_of(
                "Huge",
                "enemies",
                vec![(creature(), 1, changed("{name: X 18446744073709551615}"))],
            ),
            Some(3),
        ));
        run.play(Command::AddGroup(
            group_of(
                "After",
                "enemies",
                vec![(creature(), 1, changed("{name: X}"))],
            ),
            Some(3),
        ));
        assert_eq!(names(&run, 6..8), vec!["X 18446744073709551615", "X"]);
    }
    #[test]
    fn numbers_go_on_from_names_already_in_the_fight_and_a_lone_name_stays_plain() {
        let mut run = Run::new(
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
        assert_eq!(
            run.fight.state.participants[3].name, "Guard",
            "no other Guard, so no number"
        );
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
        let before_log = run.fight.state.log.clone();
        let before_order = run.fight.state.order.clone();
        run.fight.state.random = Random::controlled([10, 4]);
        run.play(Command::AddGroup(guard_group("Wave", 2), None));
        assert_eq!(run.undo_label(), "Undo: add Wave");
        run.page.selected = 4;
        run.setup_inputs.insert(4, "7".into());
        run.fight
            .syncs
            .insert(4, crate::combat_sync::CombatSync::default());
        run.sheet_for = Some(4);
        run.undo();
        assert_eq!(run.fight.state.participants.len(), 3);
        assert_eq!(run.fight.state.order, before_order);
        assert_eq!(run.fight.state.log, before_log);
        assert_eq!(run.current(), Some(1));
        assert_eq!(
            run.page.selected, 1,
            "a row that went away moves to the current turn"
        );
        assert!(run.setup_inputs.is_empty() && run.fight.syncs.is_empty());
        assert_eq!(run.sheet_for, None);
        assert_eq!(run.undo_label(), "Undo: next turn");
        // Undo also restores the consumed die, without resetting the source.
        run.play(Command::AddGroup(guard_group("Wave", 1), None));
        assert_eq!(run.fight.state.participants[3].initiative, Some(12));
        // Undo steps back through later steps first, in order.
        run.play(Command::Next);
        run.undo();
        run.undo();
        assert_eq!(run.fight.state.participants.len(), 3);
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
        let before = run.fight.state.participants.len();
        let mut ghost = form("  Ghost of the Mill ", "22");
        ghost.ac = "14".into();
        ghost.total = "9".into();
        ghost.count = "2".into();
        add_from(&mut run, &ghost, &[]);
        let p = &run.fight.state.participants[before];
        assert_eq!(p.name, "Ghost of the Mill 1");
        assert_eq!(
            (p.hp(), p.max_hp, p.armor_class),
            (Some(22), Some(22), Some(14))
        );
        assert_eq!(p.initiative, Some(9));
        assert_eq!(p.side, "enemies");
        assert!(p.changes.is_none(), "nothing here replaces a stat block");
        assert_eq!(p.added_from.as_ref().unwrap().group, "");
        assert!(run.fight.state.log.last().unwrap().starts_with(ONE_ADDED));
        // Undo names every row the step added, with the count the button said.
        assert_eq!(run.undo_label(), "Undo: add 2 × Ghost of the Mill");
        run.undo();
        assert_eq!(run.fight.state.participants.len(), before);
        add_from(&mut run, &ghost, &[]);
        let campaign = stored(&mut run, dir.path());
        let mut reopened = close_and_reopen(&mut run, campaign);
        let p = &reopened.fight.state.participants[before + 1];
        assert_eq!(p.name, "Ghost of the Mill 2");
        assert_eq!(p.max_hp, Some(22));
        assert_eq!(p.definition.name, "Ghost of the Mill");
        // After a restart, Undo still takes both of them out of the fight.
        assert_same_undo(&run, &reopened);
        assert_eq!(reopened.undo_label(), "Undo: add 2 × Ghost of the Mill");
        reopened.undo();
        assert_eq!(reopened.fight.state.participants.len(), before);
        assert_eq!(reopened.fight.state.order.len(), before);
    }

    #[test]
    fn recovering_run_inputs_never_plays_a_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        let first = run.fight.state.participants[0].key.clone();
        let second = run.fight.state.participants[1].key.clone();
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
        // Add reached the run file but the new draft checkpoint never ran.
        run.run_command(Command::Note(0, "Watch the door".into()));
        let mut reopened = close_and_reopen(&mut run, campaign);
        drafts.restart();
        reopened.recover(&mut drafts);
        assert_eq!(reopened.fight.state.log.len(), run.fight.state.log.len());
        assert_eq!(reopened.fight.state.participants[0].notes, "Watch the door");
        assert!(reopened.fight.state.participants[1].notes.is_empty());
        assert_eq!(reopened.tag_fields, run.tag_fields);
        assert_eq!(reopened.correct_totals, run.correct_totals);
        assert_eq!(
            reopened.inline_totals, run.inline_totals,
            "roster edits recover separately"
        );
        assert_eq!(reopened.fight.state.participants[1].initiative, Some(15));
        // A late Escape from the first field cannot cancel a newer edit of this row.
        reopened.open_initiative(1);
        let old = reopened.inline_initiative(1).unwrap();
        old.handle(&mut reopened, view::InitiativeEvent::Blur);
        reopened.open_initiative(1);
        old.handle(&mut reopened, view::InitiativeEvent::Cancel);
        assert_eq!(reopened.total_draft(1), Some("25"));
        let current = reopened.inline_initiative(1).unwrap();
        current.handle(&mut reopened, view::InitiativeEvent::Cancel);
        assert_eq!(reopened.total_draft(1), None);
        assert_eq!(reopened.total_draft(0), Some("1.5"));
        assert_eq!(
            reopened.correct_total_text(1),
            "19",
            "Escape keeps the separate Correct edit"
        );
        assert_eq!(reopened.effect_fields[&second].words, "Invisible");
        assert_eq!(reopened.note_fields, [(second, "Wait here".into())].into());
        assert_eq!(
            reopened.ad_hoc.picked.as_ref().unwrap().entry.id,
            wolf.entry.id
        );
        assert_eq!(reopened.ad_hoc.hp, "12x");
        assert_eq!(reopened.outcome, "A truce");
        assert!(!reopened.ended());
        assert_same_undo(&run, &reopened);

        reopened.ad_hoc.hp = "12".into();
        reopened.ad_hoc.total = "8".into();
        reopened.recover(&mut drafts);
        reopened.add_creature_from_form();
        let mut after_add = close_and_reopen(&mut reopened, campaign);
        drafts.restart();
        after_add.recover(&mut drafts);
        assert_eq!(after_add.fight.state.participants.len(), 4);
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
        assert_eq!(copy.state.participants[1].initiative, Some(18));
        assert_eq!(
            copy.total_draft(1),
            None,
            "matching initiative drafts end together"
        );
        assert_eq!(copy.total_draft(0), Some("1.5"));
    }

    #[test]
    fn a_creature_found_in_the_campaign_keeps_its_values_unless_the_dm_types_others() {
        let known = [known_wolf()];
        let mut run = started();
        let before = run.fight.state.participants.len();
        // The whole name typed is the same as choosing it, and has what it needs.
        let mut wolf = form("WOLF", "");
        wolf.total = "5".into();
        add_from(&mut run, &wolf, &known);
        assert_eq!(run.undo_label(), "Undo: add Wolf", "one row has no count");
        let p = &run.fight.state.participants[before];
        assert_eq!(p.max_hp, Some(20));
        assert!(p.changes.is_none());
        let mut changed = form("", "31");
        changed.picked = Some(known[0].clone());
        changed.ac = "9".into();
        changed.total = "5".into();
        add_from(&mut run, &changed, &known);
        let p = run.fight.state.participants.last().unwrap();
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
        assert!(
            run.fight
                .state
                .participants
                .last()
                .unwrap()
                .changes
                .is_none()
        );
        // iter-27-R FJ5: Lookup's `Add to fight` takes the same step with no typed values: one
        // Wolf joins with its own HP and a rolled initiative, and Undo takes only it away.
        let rows = run.fight.state.participants.len();
        let wolf = known[0].entry.clone();
        assert_eq!(run.add_to_fight_reason(&wolf), None);
        run.add_entry_to_fight(wolf.clone(), None).unwrap();
        assert_eq!(
            run.fight.state.participants.len(),
            rows + 1,
            "iter-27-R-FJ5"
        );
        let p = run.fight.state.participants.last().unwrap();
        assert_eq!((p.max_hp, p.side.as_str()), (Some(20), "enemies"));
        assert!(p.initiative.is_some() && p.changes.is_none());
        assert!(
            run.undo_label().starts_with("Undo: add Wolf"),
            "{}",
            run.undo_label()
        );
        run.undo();
        assert_eq!(
            run.fight.state.participants.len(),
            rows,
            "iter-27-R-FJ5 Undo"
        );
        // An NPC joins under its own name with that stat block, as World's form adds it.
        let mut npc = creature();
        npc.name = "Captain Varra Black".into();
        npc.kind = "npc".into();
        run.add_entry_to_fight(wolf.clone(), Some(&npc)).unwrap();
        assert!(
            run.fight
                .state
                .participants
                .iter()
                .any(|p| p.name.starts_with("Captain Varra Black")),
            "iter-27-R-FJ5 NPC"
        );
        run.undo();
        assert_eq!(run.fight.state.participants.len(), rows);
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
        assert_eq!(run.fight.state.participants.len(), rows);
        // An ended fight takes none.
        run.play(Command::End("Won".into()));
        assert!(run.add_entry_to_fight(wolf, None).is_err());
        assert_eq!(run.fight.state.participants.len(), rows);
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
    }

    #[test]
    fn an_added_creature_counts_as_the_dms_step_and_follows_the_side_rule() {
        let mut run = run();
        run.fight.initiative.grouping = Grouping::BySide;
        begin(&mut run);
        let side_total = run.fight.state.participants[0].initiative;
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
            run.fight.state.participants.last().unwrap().initiative,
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
        let p = &reopened.fight.state.participants[3];
        assert_eq!(p.name, "Captain");
        assert_eq!(p.side, "rivals");
        assert_eq!((p.hp(), p.max_hp), (Some(29), Some(30)));
        assert_eq!(p.initiative, Some(12));
        assert_eq!(p.added_from.as_ref().unwrap().group, "Rivals");
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(changes.base.max_hp, Some(20));
        assert_eq!(changes.overrides.attack_bonus, Some(1));
        assert_eq!(reopened.fight.state.order, run.fight.state.order);
        assert!(
            reopened
                .fight
                .state
                .log
                .iter()
                .any(|line| line.contains("Rivals"))
        );
        // A step after the reopening saves and opens again.
        reopened.play(Command::Next);
        reopened.save().unwrap();
        let again = Run::open(reopened.path().unwrap(), campaign).unwrap();
        assert_eq!(again.fight.state.participants[3].name, "Captain");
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
        assert_eq!(groups[2].blocked_for(None), None);
        let offered = OfferedGroups::of(&groups, Some(arena));
        assert_eq!(names(&offered.own), ["Mine"]);
        assert_eq!(names(&offered.any), ["Free"]);
        assert!(
            offered.other.is_empty(),
            "another encounter's group is not offered"
        );
        // A save from before this cannot say which is its own, so it hides none.
        let offered = OfferedGroups::of(&groups, None);
        assert!(offered.own.is_empty());
        assert_eq!(names(&offered.any), ["Free"]);
        assert_eq!(names(&offered.other), ["Mine", "Theirs"]);
    }

    #[test]
    fn a_saved_run_keeps_its_encounter_and_an_older_save_has_none() {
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
        let mut run = Run::new("Arena".into(), vec![participant], String::new()).unwrap();
        run.came_from(encounter);
        run.configure_storage(campaign, dir.path(), Initiative::default())
            .unwrap();
        run.autosave();
        let path = run.fight.storage.as_ref().unwrap().path.to_path_buf();
        assert_eq!(Run::open(&path, campaign).unwrap().source, Some(encounter));

        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        saved.as_object_mut().unwrap().remove("source");
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(Run::open(&path, campaign).unwrap().source, None);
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
        let mut run = Run::new("Ambush".into(), participants, String::new()).unwrap();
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
            run.fight.state.participants[absent].present = false;
            run.fight.count_step();
            let rated = rating(&mut run).0;
            assert_eq!(
                (rated.characters, rated.budgets, rated.xp),
                (characters, [1000, 1500, 2000], xp)
            );
        }
        for p in &mut run.fight.state.participants[..5] {
            p.present = false;
        }
        run.fight.count_step();
        assert!(
            !run.arrival_words().unwrap().contains_key(&group.id),
            "no character is present"
        );
        for p in &mut run.fight.state.participants {
            p.present = true;
        }
        run.fight.count_step();
        assert_eq!(rating(&mut run).0.xp, 800);
        // Point 1 of the third review: a group that is no longer offered here (it now belongs
        // to another encounter) drops its kept Arrivals line; an offered one keeps it.
        let mut elsewhere = (*group_of("Elsewhere", "enemies", Vec::new())).clone();
        elsewhere.encounter = Some(Uuid::new_v4());
        let elsewhere = Arc::new(elsewhere);
        run.source = Some(Uuid::new_v4());
        run.set_groups(Arc::new(vec![group.clone(), elsewhere.clone()]));
        run.arrival_lines.seed(group.id);
        run.arrival_lines.seed(elsewhere.id);
        run.keep_offered_lines();
        assert!(
            run.arrival_lines.holds(&group.id) && !run.arrival_lines.holds(&elsewhere.id),
            "iter-29-R1 point 1: only offered groups keep their lines"
        );
        run.source = None;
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
        run.arrival_offer.pick(group.id);
        run.arrival_offer.focus.set(None);
        run.arrival_offer.pick(group.id);
        let name = group.name.clone();
        assert_eq!(rows(&run), ["From group search 1".to_owned(), name.clone()]);
        assert_eq!(
            run.arrival_offer.focus.get(),
            Some(group.id),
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
        reopened.set_reads(Uuid::new_v4(), &Arc::new(vec![watch.clone()]), &level_four);
        assert_eq!(
            preview(&mut reopened, &watch),
            (1000, 200),
            "the saved run keeps both sides"
        );
        reopened.undo();
        assert_eq!(
            preview(&mut reopened, &watch),
            (1000, 200),
            "Undo of the allies keeps the watch neutral"
        );
        reopened.undo();
        assert!(
            reopened.fight.state.sides.is_empty(),
            "Undo removes the joining sides"
        );
        assert_eq!(
            preview(&mut reopened, &watch),
            (2400, 1800),
            "Undo lets the edited group bring its own choices"
        );
        run = reopened;
        run.set_groups(Arc::new(vec![group.clone(), allies.clone()]));
        // FK3, SK3 (iter-29 G129): after a made-up creature joins, its XP is not known; every
        // joining group keeps its fight, with no word and whose XP it is.
        let made_up = with("splat_creature", "{type: undead}");
        run.fight.state.participants.push(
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
            run.fight.count_step();
            let (fight, _) = &run.arrival_words().unwrap()[&id];
            (
                fight.rating.is_some(),
                fight.missing.as_ref().and_then(|missing| missing.words()),
            )
        };
        let ghost = run.fight.state.participants.last().unwrap().name.clone();
        for id in [group.id, allies.id] {
            assert_eq!(
                missing(&mut run, id),
                (false, Some(format!("XP not known: {ghost}")))
            );
        }
        run.fight.state.participants.pop();
        // A saved sheet that is gone or cannot be read after the run started: the run's old
        // copy never gives the level, so the word does not show; the line names whose level.
        let hero = format!("Level not known: {}", run.fight.state.participants[0].name);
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
        run.fight.initiative.grouping = Grouping::Identical;
        // Only one die: a second roll would fail.
        run.fight.state.random = Random::controlled([10]);
        run.play(Command::AddGroup(mixed_group(), None));
        for p in &run.fight.state.participants[3..] {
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
            let max = run.fight.state.participants[row].max_hp;
            run.play(Command::Health(row, Some(hp), max));
        }
        run.play(Command::InitiativeBy(4, start::InitiativeBy::Score));
        run.play(Command::HpBy(4, start::HpBy::Average));
        let rows: Vec<_> = run
            .fight
            .state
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
        run.fight.state.random = Random::controlled([5, 8, 11]);
        run.play(Command::RollNpcs(Grouping::Identical));
        let totals: Vec<_> = run
            .fight
            .state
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
        run.fight.initiative.grouping = Grouping::Individual;
        run.fight.state.random = Random::controlled([10, 6, 15]);
        run.play(Command::AddGroup(mixed_group(), None));
        let totals: Vec<_> = run.fight.state.participants[3..]
            .iter()
            .map(|p| p.initiative)
            .collect();
        assert_eq!(totals, vec![Some(12), Some(5), Some(14)]);
        // M-R0.3: a bonus is signed as everywhere a bonus shows (`design::signed`): `+2`, and a
        // minus sign, never a hyphen, before 1.
        let words = run.fight.state.log.last().cloned().unwrap_or_default();
        assert!(
            words.contains("10 +2 = 12")
                && words.contains("6 \u{2212}1 = 5")
                && !words.contains("-1"),
            "m-r0-3-signed: {words}"
        );
        run.play(Command::AddGroup(mixed_group(), Some(9)));
        assert!(
            run.fight.state.participants[6..]
                .iter()
                .all(|p| p.initiative == Some(9))
        );
    }
    #[test]
    fn by_side_joins_the_side_or_rolls_once_for_a_side_with_none() {
        let mut run = run();
        run.fight.initiative.grouping = Grouping::BySide;
        begin(&mut run);
        run.fight.state.random = Random::controlled([]);
        run.play(Command::AddGroup(mixed_group(), None));
        assert!(
            run.fight.state.participants[3..]
                .iter()
                .all(|p| p.initiative == Some(20)),
            "the first total on its side, with no die"
        );
        run.fight.state.random = Random::controlled([6]);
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
        let p = &run.fight.state.participants;
        assert_eq!(p[6].initiative, Some(8), "the new side rolled once");
        assert_eq!(p[7].initiative, Some(8));
        assert_eq!(p[8].initiative, Some(20), "this member's own side");
        assert!(
            run.fight
                .state
                .log
                .last()
                .unwrap()
                .contains("Joins enemies at\u{a0}20")
        );
    }
    #[test]
    fn explicit_makes_each_addition_its_own_initiative_group() {
        let mut run = run();
        run.fight.initiative.grouping = Grouping::Explicit;
        run.fight.state.random = Random::controlled([10, 3]);
        run.play(Command::AddGroup(mixed_group(), None));
        run.play(Command::AddGroup(mixed_group(), None));
        let group = |i: usize| run.fight.state.participants[i].initiative_group.clone();
        assert!(group(3).is_some());
        assert_eq!(group(3), group(5));
        assert_ne!(group(3), group(6));
        assert_eq!(run.fight.state.participants[5].initiative, Some(12));
        assert_eq!(run.fight.state.participants[6].initiative, Some(5));
        // The later roll keeps them so.
        run.fight.state.participants[..3]
            .iter_mut()
            .for_each(|p| p.npc = false);
        run.fight.state.random = Random::controlled([1, 2]);
        run.play(Command::RollNpcs(Grouping::Explicit));
        assert_eq!(run.fight.state.participants[3].initiative, Some(3));
        assert_eq!(run.fight.state.participants[5].initiative, Some(3));
        assert_eq!(run.fight.state.participants[8].initiative, Some(4));
    }
    #[test]
    fn a_typed_total_uses_no_dice_under_any_rule() {
        for grouping in Grouping::ALL {
            let mut run = run();
            run.fight.initiative.grouping = grouping;
            run.fight.state.random = Random::controlled([]);
            run.play(Command::AddGroup(mixed_group(), Some(17)));
            assert!(
                run.fight.state.participants[3..]
                    .iter()
                    .all(|p| p.initiative == Some(17)),
                "{grouping:?}"
            );
            assert!(
                run.fight
                    .state
                    .log
                    .last()
                    .unwrap()
                    .contains("entered by the DM")
            );
        }
    }
    #[test]
    fn a_group_that_cannot_join_leaves_the_run_as_it_was() {
        let check = |run: &mut Run, group: Arc<RunGroup>, total: Option<i64>, words: &str| {
            let before = serde_json::to_value(&run.fight.state).unwrap();
            let step = (run.fight.history.len(), run.undo_label());
            let error = run.apply(Command::AddGroup(group, total)).unwrap_err();
            assert!(error.contains(words), "{error}");
            assert_eq!(
                serde_json::to_value(&run.fight.state).unwrap(),
                before,
                "{words}"
            );
            assert_eq!((run.fight.history.len(), run.undo_label()), step, "{words}");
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
        assert_eq!(run.fight.state.participants[3].hp(), Some(9));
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
        run.fight.initiative.grouping = Grouping::Individual;
        for dice in [vec![], vec![7]] {
            run.fight.state.random = Random::controlled(dice);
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
        assert!(plain.changes.is_none() && plain.added_from.is_none());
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
        assert_eq!(p.started.as_ref().unwrap().hp, Some(30));
        assert_eq!(p.started.as_ref().unwrap().conditions.len(), 2);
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
        let mut run = Run::new("Arena".into(), members, String::new()).unwrap();
        run.fight.state.random = Random::controlled([3, 9]);
        run.play(Command::RollNpcs(Grouping::Identical));
        let totals: Vec<_> = run
            .fight
            .state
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
        let mut run = Run::new("Arena".into(), vec![p], String::new()).unwrap();
        run.play(Command::Initiative(0, Some(9)));
        run.play(Command::Begin);
        let campaign = stored(&mut run, dir.path());
        let reopened = close_and_reopen(&mut run, campaign);
        let p = &reopened.fight.state.participants[0];
        assert_eq!(p.max_hp, Some(30));
        assert_eq!(p.side, "rivals");
        let changes = p.changes.as_ref().unwrap();
        assert_eq!(changes.overrides.damage_bonus, Some(2));
        assert_eq!(changes.base.max_hp, Some(20));
    }
    #[test]
    fn a_save_from_before_groups_and_overrides_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = started();
        let campaign = stored(&mut run, dir.path());
        let path = run.path().unwrap().to_path_buf();
        let mut saved: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for p in saved["state"]["participants"].as_array().unwrap() {
            assert!(p.get("changes").is_none() && p.get("added_from").is_none());
        }
        // A custom side in a former run stays hostile even if a neutral group joins it.
        assert!(saved["state"].get("sides").is_none());
        saved["state"]["participants"][1]["side"] = "watch".into();
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        let reopened = Run::open(&path, campaign).unwrap();
        let mut group = splat::content::sides::Sides::default();
        group.set("watch", false);
        assert_eq!(
            reopened.fight.state.sides.joining("watch", &group),
            splat::content::sides::Role::Foe,
            "a former run keeps its existing foes"
        );
        assert!(
            reopened
                .fight
                .state
                .participants
                .iter()
                .all(|p| p.changes.is_none())
        );
    }
    #[test]
    fn a_changed_arrival_keeps_its_changes_through_setup_and_combat() {
        let mut run = run();
        run.set_groups(Arc::new(vec![mixed_group(), guard_group("Wave", 2)]));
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
        let p = &run.fight.state.participants[3];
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
        for text in ["-", "--2", "9223372036854775808"] {
            let mut run = started();
            let wave = guard_group("Wave", 1);
            let id = wave.id;
            run.set_groups(Arc::new(vec![wave]));
            run.group_totals.insert(id, text.into());
            let count = run.fight.state.participants.len();
            let history = run.fight.history.len();
            run.add_group_from_panel(id);
            assert_eq!(run.fight.state.participants.len(), count, "{text}");
            assert_eq!(run.fight.history.len(), history);
            assert_eq!(run.group_totals.get(&id).unwrap(), text);
            assert_eq!(
                run.error.as_deref(),
                Some("Enter a whole number, or clear the field to roll.")
            );
            run.ad_hoc = form("Ghost", "9");
            run.ad_hoc.total = text.into();
            run.add_creature_from_form();
            assert_eq!(run.fight.state.participants.len(), count, "{text}");
            assert_eq!(run.fight.history.len(), history);
            assert_eq!(run.ad_hoc.total, text);
            assert!(run.creature_add().blocked().is_some());
            run.ad_hoc.total = "−3".into();
            run.add_creature_from_form();
            assert_eq!(run.fight.state.participants[count].initiative, Some(-3));
        }
    }

    #[test]
    fn a_drop_uses_the_total_typed_beside_the_group_and_a_failure_keeps_it() {
        let mut run = started();
        let wave = guard_group("Wave", 1);
        let id = wave.id;
        run.set_groups(Arc::new(vec![wave]));
        run.group_totals.insert(id, "13".into());
        run.add_group_from_panel(id);
        assert_eq!(run.fight.state.participants[3].initiative, Some(13));
        assert!(!run.group_totals.contains_key(&id), "used once");
        run.add_group_from_panel(Uuid::new_v4());
        assert_eq!(
            run.fight.state.participants.len(),
            4,
            "a group no longer there adds nothing"
        );
        run.fight.state.random = Random::controlled([]);
        run.add_group_from_panel(id);
        assert!(run.error.is_some());
    }
}
