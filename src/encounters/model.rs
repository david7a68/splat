//! The Encounters page as plain data, and its acts, for the GPUI page
//! (`src/gui/pages/encounters/`). The page calls the acts here and in `Encounters`, so the logic
//! has one home. Nothing here draws or measures:
//! a view fits the words itself.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::*;
use crate::design::memo::{Memo, Revision};
use crate::design::outcome::plain::PlainLine;
use crate::encounter_run::{RunGroup, SavedRunInfo};
use splat_content::matching::KeyedNames;
use std::path::PathBuf;

pub use super::disk::DiskView;
pub use super::forms::{
    CreatureAct, CreatureField, CreatureView, DuplicateRepair, NarrowPane, UnusedCreature,
};
pub use super::groups::view::{
    BelongsDetail, BelongsMatches, BelongsRevision, BelongsRow, ChangeEdit, ChangeHow,
    ChangeRowView, ChangesForm, ChangesOf, GroupAt, GroupCard, GroupFields, MemberTarget, OwnedAct,
    OwnedGroups, SideView, change_loot_key, encounter_loot_key,
};
pub use super::groups::{ANY_ENCOUNTER, GroupEdit, GroupView, MemberAct, MemberRow};
pub use super::results_key::{KeyWatch, dead_keys};

/// What the page shows now (`Encounters::show_page`).
pub enum PageShown {
    /// Another campaign's encounter is open: its fault stands in place of the page.
    OtherCampaign(Box<PlainLine<FooterPress>>),
    List,
    Encounter,
    Group,
}

/// A saved encounter can keep a loot preview while another editor takes its place.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum DraftChoices {
    #[default]
    None,
    Preview,
    Editing(PendingChoice),
}

/// Only an unfinished input can hold the editor on screen. Keep its reason
/// with the draft that owns it, including when another form is visible.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PendingChoice {
    Loot,
    Effect,
    Side,
}

impl PendingChoice {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Loot => "Finish or discard the pending loot first.",
            Self::Effect => "Add or clear the pending effect first.",
            Self::Side => "Finish or clear the side name first.",
        }
    }
}

/// The one button that shows and handles Ctrl+S.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    Creature,
    Group,
    Encounter,
}

/// A footer line (`design::outcome::plain`): a kept result's press carries its store's ticket,
/// so it reaches only the entry the line showed (`Encounters::footer_press`).
pub type Line = PlainLine<FooterPress>;

/// The list's header.
pub struct Header {
    pub context: Option<&'static str>,
    pub new_blocked: Option<&'static str>,
    pub group_blocked: Option<&'static str>,
    pub reload_blocked: Option<&'static str>,
}

/// The list's body.
pub enum Body {
    /// The first read of the campaign is in progress.
    Reading,
    /// Nothing is read yet (a failed read: the footer says why).
    Nothing,
    /// No encounter, run or group yet.
    Empty {
        issues: Vec<String>,
    },
    Ledger(Box<Ledger>),
}

/// In progress, Ready to run, Groups and History.
/// What the ledger's data is made from (issue #1048). The page sets them each frame; their
/// revision changes only when one of them does, and the data is made again only then.
#[derive(PartialEq, Eq)]
pub(super) struct LedgerInputs {
    order: LedgerOrder,
    loading: bool,
    start_blocked: Option<&'static str>,
    group_blocked: Option<&'static str>,
    history_blocked: Option<&'static str>,
    /// The ended run read in History.
    history_read: crate::design::memo::Revision,
    planned: Option<crate::design::memo::Revision>,
    /// The clock the age words were made at; it moves when the first of them changes.
    clock: u64,
}

/// The subset that determines the names and their places in the search. An age word,
/// a plan or a disclosure can change the body while leaving the index alone.
#[derive(Clone, PartialEq, Eq)]
struct LedgerOrder {
    /// The read of the encounters, groups and their faults (a save of an encounter is a new
    /// revision too).
    snapshot: Option<Uuid>,
    /// The read of the run folder (`take_run_list`).
    runs: Option<crate::design::memo::Revision>,
    /// The open run as it is now.
    open: Option<SavedRunInfo>,
    /// History groups the runs by the sessions of their latest events.
    history: Option<(crate::design::memo::Revision, u64)>,
}

pub struct Ledger {
    pub issues: Vec<String>,
    pub in_progress: Vec<RunRow>,
    /// After the count: the rows' order (`Arranged::in_progress_order`).
    pub in_progress_order: Option<&'static str>,
    /// Why there is no row: the run folder's fault, or no unfinished run.
    pub in_progress_reason: Option<String>,
    /// Beside the rows, never in their count: each file of the run folder that does not read
    /// (#1165). Whether it holds an unfinished fight is unknown, so In progress names it apart.
    pub unread: Vec<crate::encounter_run::UnreadRunFile>,
    pub ready: Vec<ReadyRow>,
    /// At least one encounter has moved out of Ready after play.
    pub played: bool,
    pub groups: Vec<GroupSet>,
    pub history: History,
}

/// The saved encounter note, separate from a run's own state. Load and Save both publish
/// this with the template. A selection never reads a file or opens an editor.
pub struct Preview {
    pub file: crate::lookup::NoteFile,
    pub roster: Vec<(u64, Participant)>,
    pub notes: Arc<str>,
    pub loot: Vec<String>,
}

#[derive(Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct Participant {
    pub name: String,
    pub side: String,
    pub cr: Option<String>,
    pub hp: Option<String>,
    pub ac: Option<i64>,
    pub loot: Option<String>,
    pub note: Option<String>,
    pub creature: Option<Uuid>,
}

pub(super) fn starting_hp(max: i64, initial: Option<&Mapping>, party: bool) -> String {
    let value = |field: &str| initial?.get(field)?.as_u64();
    let mut text = match value("hp") {
        Some(hp) => design::fraction(hp, max),
        None if party => format!("{max} max"),
        None => max.to_string(),
    };
    if let Some(temp) = value("temporary_hp").filter(|n| *n > 0) {
        text.push_str(&format!(" {} +{temp}", icons::TEMP_HP));
    }
    text
}

impl Participant {
    pub fn counted_name(&self, count: u64) -> String {
        crate::difficulty::counted_name(count as usize, &self.name)
    }

    fn new(entry: &Entry, side: &str, changes: &Overrides, initial: Option<&Mapping>) -> Self {
        let base = splat::content::overrides::Base::of(entry, side);
        let stats = changes.resolve(&base).ok();
        Self {
            creature: Some(entry.id),
            name: changes
                .name
                .as_deref()
                .map_or_else(|| entry.name.clone(), |name| name.trim().to_owned()),
            side: design::reader::human_label(changes.side.as_deref().unwrap_or(side)),
            cr: crate::library::presentation::challenge_text(entry)
                .and_then(|text| text.split_whitespace().next())
                .map(str::to_owned),
            hp: stats.as_ref().and_then(|stats| stats.max_hp).map(|max| {
                starting_hp(
                    max,
                    initial,
                    entry.fields.contains_key("splat_external")
                        || entry.fields.contains_key("splat_party"),
                )
            }),
            ac: stats.and_then(|stats| stats.armor_class),
            loot: changes.loot.clone(),
            note: changes.note.clone(),
        }
    }
}

/// The ledger and preparation share one partition. A change to any displayed
/// stat splits both counts. Base name and missing XP must also survive a rename.
pub(super) fn encounter_roster(
    setup: &Setup,
    catalogue: &Catalogue,
    known: &BTreeMap<String, String>,
    synced_sheet: impl Fn(Uuid) -> bool,
) -> (Vec<(u64, Participant)>, crate::difficulty::Summary) {
    let mut summary = crate::difficulty::Summary::default();
    let mut characters = BTreeSet::new();
    let mut grouped = BTreeMap::new();
    let mut changed = false;
    for slot in &setup.roster {
        let entry = slot.definition(catalogue);
        let count = slot.count();
        let side = slot.side_now();
        let overrides = Overrides::parse(&slot.overrides);
        changed |= overrides
            .as_ref()
            .map_or(!slot.overrides.is_empty(), |o| o.changes_creature());
        let member = match (entry, overrides) {
            (Some(entry), Ok(changes)) => Participant::new(
                entry,
                side,
                &changes,
                (!setup.combat_sync || !synced_sheet(entry.id)).then_some(&slot.initial),
            ),
            _ => Participant {
                creature: entry.map(|entry| entry.id),
                name: roster_name(slot, entry, known),
                side: design::reader::human_label(side),
                cr: None,
                hp: None,
                ac: None,
                loot: None,
                note: None,
            },
        };
        let party = row_count::is_party(side);
        if party {
            let amount = match entry {
                Some(e)
                    if e.fields.contains_key("splat_external")
                        || e.fields.contains_key("splat_character") =>
                {
                    usize::from(characters.insert(e.id))
                }
                _ => usize::try_from(count).unwrap_or(1),
            };
            summary.party = summary.party.saturating_add(amount);
        }
        let no_xp = !party
            && sides::encounter(&setup.sides, side) == Role::Foe
            && entry.and_then(crate::difficulty::creature_xp).is_none();
        let base = roster_base_name(slot, entry, known);
        let total = grouped.entry((member, base, no_xp, party)).or_insert(0u64);
        *total = total.saturating_add(count);
    }
    let mut roster = Vec::with_capacity(grouped.len());
    for ((member, base, no_xp, party), count) in grouped {
        if !party {
            let n = usize::try_from(count).unwrap_or(1);
            summary.members.push(if member.name == base {
                crate::difficulty::Member::new(n, base, no_xp)
            } else {
                crate::difficulty::Member::renamed(n, &member.name, &base, no_xp)
            });
        }
        roster.push((count, member));
    }
    // Loot alone does not change a creature.
    if changed {
        summary.facts.push(crate::difficulty::Fact::Changed);
    }
    roster.sort_by(|(_, a), (_, b)| a.side.cmp(&b.side).then_with(|| a.name.cmp(&b.name)));
    (roster, summary)
}

impl Preview {
    pub(super) fn encounter(
        entry: &Entry,
        setup: &Setup,
        catalogue: &Catalogue,
        known: &BTreeMap<String, String>,
        synced_sheet: impl Fn(Uuid) -> bool,
    ) -> (Self, crate::difficulty::Summary) {
        let prose = splat::content::list_formats::prose(entry);
        let list::Notes {
            body: notes, loot, ..
        } = list::notes_and_loot(prose);
        let (roster, summary) = encounter_roster(setup, catalogue, known, synced_sheet);
        (
            Self {
                file: crate::lookup::NoteFile::of(entry),
                roster,
                notes: notes.trim_end().into(),
                loot,
            },
            summary,
        )
    }

    pub(super) fn group(group: &crate::encounter_run::RunGroup) -> Self {
        Self {
            file: crate::lookup::NoteFile::new(group.id, &group.path),
            notes: group.notes.trim_end().into(),
            roster: group
                .members
                .iter()
                .map(|member| {
                    (
                        member.count,
                        Participant::new(&member.entry, &group.side, &member.overrides, None),
                    )
                })
                .collect(),
            loot: Vec::new(),
        }
    }
}

impl Encounters {
    pub fn ledger_preview(&self, path: &str) -> Option<&Preview> {
        self.snapshot.as_ref()?.previews.get(path)
    }
}

/// An In progress row: a paused run, or the open one.
pub struct RunRow {
    pub target: super::RunTarget,
    pub path: PathBuf,
    pub name: String,
    /// Its second line; it starts with the run icon unless the run is open.
    pub detail: String,
    /// The open run's state word (`Running`), with its link back.
    pub open: Option<String>,
    pub edit: Option<String>,
    pub blocked: Option<&'static str>,
    /// `Start another fight`, with its reason when it waits.
    pub start_another: Option<(String, Option<&'static str>)>,
    /// `Delete the saved run`, with its reason when it waits; none for the open run.
    pub delete: Option<Option<&'static str>>,
}

/// A Ready to run row.
pub struct ReadyRow {
    pub note: groups::Shown,
    pub name: String,
    /// Only a duplicate has a file in its displayed name. Search still indexes the note name.
    search_name: Option<String>,
    pub detail: String,
    /// The difficulty's form after the detail: each part with whether it is the word.
    pub form: Vec<(String, bool)>,
    /// The party's budgets, on hover over the word.
    pub budgets: Option<String>,
    pub xp: Option<String>,
    pub difficulty: Option<&'static str>,
    pub start_blocked: Option<&'static str>,
    /// The short reason Start waits, painted after it; `go_to_run` adds the link to the run.
    pub short_reason: Option<&'static str>,
    pub go_to_run: bool,
    /// `Planned in Session 4`: the sessions whose plan links this encounter (`PlannedIn`).
    pub planned: Option<String>,
    pub plans: Arc<[(String, Uuid)]>,
    /// Why `Remove` waits: a saved run of it keeps it (`list::has_saved_run`). The menu shows
    /// `Remove` either way, blocked with this reason.
    pub remove_blocked: Option<&'static str>,
}

/// One sub-heading of Groups and its rows.
pub struct GroupSet {
    pub title: String,
    pub rows: Vec<GroupRow>,
}

/// A ledger row by what it is, not by its place: the key of the list's search.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RowKey {
    Unread(PathBuf),
    /// A run (In progress, History), by its file.
    Run(PathBuf),
    /// A Ready encounter, by its file.
    Encounter(String),
    /// A group, by its file.
    Group(String),
}

/// One row's place in the ledger. The order is the order of the sections and their rows.
/// An unread file has one place in the search and appears in both run sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LedgerRow {
    Run(usize),
    Unread(usize),
    Ready(usize),
    Group(usize, usize),
    Past(usize, usize),
}

/// The rows to list, in ledger order. An empty search uses the whole list kept at the read.
pub type LedgerFound = Vec<LedgerRow>;

/// A change of name replaces one entry in the name index. A change of order (including a
/// run moving from one session to another) changes the places its keys lead to.
#[derive(Default)]
pub(super) struct LedgerSearch {
    synced: Option<LedgerOrder>,
    names: KeyedNames<RowKey>,
    places: std::collections::HashMap<RowKey, LedgerRow>,
    all: Arc<LedgerFound>,
    kept: Option<(String, Revised<Arc<LedgerFound>>)>,
}

impl LedgerSearch {
    /// List the places and the names together, once per change of order. A later search looks
    /// up only its matches and sorts those places, without visiting other rows or headings.
    fn sync(&mut self, ledger: &Ledger, order: &LedgerOrder) {
        if self.synced.as_ref() == Some(order) {
            return;
        }
        self.synced = Some(order.clone());
        let runs = ledger.in_progress.iter().enumerate().map(|(at, row)| {
            (
                RowKey::Run(row.path.clone()),
                row.name.as_str(),
                LedgerRow::Run(at),
            )
        });
        let unread = ledger.unread.iter().enumerate().map(|(at, file)| {
            (
                RowKey::Unread(file.path.to_path_buf()),
                &*file.name,
                LedgerRow::Unread(at),
            )
        });
        let ready = ledger.ready.iter().enumerate().map(|(at, row)| {
            (
                RowKey::Encounter(row.note.path().to_owned()),
                row.search_name.as_deref().unwrap_or(&row.name),
                LedgerRow::Ready(at),
            )
        });
        let groups = ledger.groups.iter().enumerate().flat_map(|(set, group)| {
            group.rows.iter().enumerate().map(move |(at, row)| {
                (
                    RowKey::Group(row.note.path().to_owned()),
                    row.name.as_str(),
                    LedgerRow::Group(set, at),
                )
            })
        });
        let past = ledger
            .history
            .sessions
            .iter()
            .enumerate()
            .flat_map(|(session, (_, rows))| {
                rows.iter().enumerate().map(move |(at, row)| {
                    (
                        RowKey::Run(row.path.clone()),
                        row.name.as_str(),
                        LedgerRow::Past(session, at),
                    )
                })
            });
        let rows = runs.chain(unread).chain(ready).chain(groups).chain(past);
        self.places.clear();
        let mut all = Vec::new();
        self.names.sync(rows.map(|(key, name, place)| {
            self.places.insert(key.clone(), place);
            all.push(place);
            (key, name)
        }));
        self.all = Arc::new(all);
        self.kept = None;
    }

    fn found(&mut self, words: &str) -> Revised<Arc<LedgerFound>> {
        let words = words.trim().to_lowercase();
        if let Some((kept, found)) = &self.kept
            && *kept == words
        {
            return found.clone();
        }
        let rows = if words.is_empty() {
            self.all.clone()
        } else {
            let mut rows: Vec<_> = self
                .names
                .holding(&words)
                .map(|key| self.places[key])
                .collect();
            rows.sort_unstable();
            Arc::new(rows)
        };
        let found = Revised::new(rows);
        self.kept = Some((words, found.clone()));
        found
    }
}

pub struct GroupRow {
    pub note: groups::Shown,
    pub xp: Option<String>,
    pub members: String,
    pub summary: String,
    pub name: String,
    pub detail: String,
    pub blocked: Option<&'static str>,
    pub warning: Option<&'static str>,
    /// Each member fault: its message and whether its repair is Packages (else Edit group).
    pub faults: Vec<(PlainLine<()>, bool)>,
    /// The group's own problems (no member can join), in the warning tone.
    pub problems: Vec<String>,
}

/// History.
pub struct History {
    pub unread_folder: bool,
    /// Why it is empty or cannot be read; then nothing else shows.
    pub reason: Option<String>,
    pub sessions: Vec<(String, Vec<PastRow>)>,
}

pub struct PastRow {
    pub target: super::RunTarget,
    pub id: Option<Uuid>,
    pub path: PathBuf,
    pub name: String,
    pub label: String,
    pub detail: String,
    pub delete_blocked: Option<&'static str>,
    /// Start fight and Edit for its encounter, while it exists.
    pub template: Option<(String, Option<&'static str>)>,
    /// Only a played encounter that has left Ready can return to it.
    pub keep_ready: Option<Uuid>,
    pub continue_blocked: Option<&'static str>,
    pub read: Option<ReadRun>,
}

/// The ended run read in History.
pub struct ReadRun {
    pub id: uuid::Uuid,
    pub end_reason: String,
    /// Why it cannot go on, standing where Continue fight would be.
    pub not_last: Option<String>,
    pub continue_blocked: Option<&'static str>,
    pub rows: Vec<FinalRow>,
    pub log: Vec<String>,
}

/// A Final state row: its name, HP, temporary HP, then the rest in their colours.
pub struct FinalRow {
    pub name: String,
    pub hp: String,
    pub temp: Option<String>,
    pub rest: Vec<(String, crate::design::Color)>,
}

const NEW_GROUP_HINT: &str = "A reusable set of creatures to add to a running encounter";

impl Encounters {
    /// What `show_page` does before it draws: the campaign check, and which view shows.
    pub fn page_frame(&mut self, campaigns: &Campaigns) -> Option<PageShown> {
        let active = campaigns.active_campaign()?;
        if self
            .active
            .as_ref()
            .is_none_or(|c| c.id != active.id || c.path != active.path)
        {
            let fault = design::outcome::FaultMessage::new(&EncounterFault::PreviousCampaignDraft);
            return Some(PageShown::OtherCampaign(Box::new(fault.into_plain())));
        }
        if self.draft_dirty() {
            self.message = None;
        }
        Some(if self.group_draft.is_some() {
            self.group_in_plan = false;
            PageShown::Group
        } else if self.draft.is_some() {
            PageShown::Encounter
        } else {
            PageShown::List
        })
    }

    /// The view supplies the visible target. Its own checks still apply at the press.
    pub fn save_by_key_now(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        modules: &[Module],
        target: SaveTarget,
    ) {
        match target {
            SaveTarget::Creature if self.creature_dirty() => {
                self.creature_act(CreatureAct::Save, active, modules)
            }
            SaveTarget::Group if self.group_disk().is_none() => {
                self.group_head_act(ctx, active, modules, HeadAct::Save);
            }
            SaveTarget::Encounter
                if self.encounter_dirty()
                    && !self.save_refused
                    && self.encounter_disk().is_none() =>
            {
                self.editor_head_act(ctx, active, modules, HeadAct::Save);
            }
            _ => {}
        }
    }

    /// Whether the campaign's encounters are read.
    pub fn loaded(&self) -> bool {
        self.snapshot.is_some()
    }

    /// The open draft's roster, by each row's key, with its initiative group: what a test
    /// tells rows apart by.
    #[cfg(any(test, feature = "test-support"))]
    pub fn roster_slots(&self) -> Vec<(String, Option<String>)> {
        self.draft
            .iter()
            .flat_map(|draft| &draft.setup.roster)
            .map(|slot| {
                let group = slot.extra.get("initiative_group").and_then(Value::as_str);
                (slot.key.clone(), group.map(str::to_owned))
            })
            .collect()
    }

    /// The open draft's roster, by each row's shown name.
    pub fn roster_names(&self) -> Option<Vec<String>> {
        let draft = self.draft.as_ref()?;
        let no_names = BTreeMap::new();
        let snapshot = self.snapshot.as_ref();
        Some(
            draft
                .setup
                .roster
                .iter()
                .map(|slot| {
                    let definition =
                        snapshot.and_then(|snapshot| slot.definition(&snapshot.catalogue));
                    roster_name(
                        slot,
                        definition,
                        snapshot.map_or(&no_names, |snapshot| &snapshot.known_creature_names),
                    )
                })
                .collect(),
        )
    }

    /// The saved encounters' names, as the list has them.
    pub fn saved_names(&self) -> Vec<String> {
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot
                .templates
                .iter()
                .map(|template| template.name.clone())
                .collect()
        })
    }

    /// A selection reads only the final state. Never resume a changed save by focusing it.
    pub fn history_recap(&self, row: &PastRow) -> Result<ReadRun, String> {
        let active = self
            .active
            .as_ref()
            .ok_or_else(|| "Choose a campaign.".to_owned())?;
        let mut summary = crate::encounter_run::fight_summary(&row.path, active.id)?;
        if !summary.ended || Some(summary.id) != row.id {
            return Err("This saved fight changed. Reload from disk.".into());
        }
        summary.log.clear();
        Ok(read_run(&summary, None, None))
    }

    /// Both the summary and expanded log follow the same last-play rule.
    pub fn update_recap(read: &mut ReadRun, row: &PastRow, timeline: &crate::timeline::Book) {
        read.continue_blocked = row.continue_blocked;
        read.not_last = continue_rule(timeline, read.id).map(|reason| {
            crate::encounter_run::continue_reason(reason, row.template.is_some()).to_owned()
        });
    }

    pub fn history_rewards(&self, id: Uuid) -> Option<&splat_session_records::rewards::Rewards> {
        self.history_read
            .as_ref()
            .filter(|read| read.summary.id == id)
            .map(|read| &read.rewards)
    }

    /// Whether an ended run is read in History.
    pub fn history_open(&self) -> bool {
        self.history_read.is_some()
    }

    /// Select a newly opened run once, including when a plan opens the same file again.
    pub fn take_history_reveal(&mut self) -> Option<PathBuf> {
        if std::mem::take(&mut self.history_reveal) {
            self.history_read.as_ref().map(|read| read.path.clone())
        } else {
            None
        }
    }

    /// The one writer of the ended run read in History: each change is a new revision of it,
    /// so the ledger is made again (`LedgerInputs::history_read`).
    pub(super) fn set_history_read(&mut self, read: Option<HistoryRead>) {
        self.history_read.revise(|kept| {
            *kept = read;
            crate::design::memo::Changed::Yes
        });
    }

    /// The list's header: its context and why each action waits.
    pub fn list_header(&self) -> Header {
        let loading = self.reading.busy();
        let blocked = self.draft_dirty().then_some(BLOCKED_BY_DRAFT);
        let reading = loading.then_some("Still reading this campaign.");
        let reload_blocked = blocked.or(reading).or(self.settings_draft_waits());
        Header {
            context: self.snapshot.is_none().then_some("Reading encounters…"),
            new_blocked: blocked.or(reading),
            group_blocked: blocked.or(reading),
            reload_blocked,
        }
    }

    /// The hint of New group.
    pub fn new_group_hint() -> &'static str {
        NEW_GROUP_HINT
    }

    /// New group, from the list's header or its empty state.
    pub fn new_group(&mut self) {
        self.new_named_group("");
    }

    pub(super) fn new_named_group(&mut self, name: &str) {
        let group = GroupDraft::new();
        let base = if name.trim().is_empty() {
            group.title()
        } else {
            name
        };
        let name = groups::free_name(
            base,
            self.snapshot.iter().flat_map(|s| {
                s.plan_groups
                    .iter()
                    .map(|g| g.name.as_str())
                    .chain(s.templates.iter().map(|t| t.name.as_str()))
            }),
        );
        self.search.clear();
        self.group_in_plan = false;
        self.group_draft = Some(group);
        self.edit_group(|group| group.name(&name));
        self.expanded = None;
        self.focus_name = true;
        self.error = None;
        self.message = None;
    }

    /// Reload from disk: a run stays open through it, so only the content is read again.
    pub fn reload_from_disk(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        campaigns: &Campaigns,
    ) {
        // The DM acted on the whole list: a refused Undo's answer there ends.
        design::results::undo::answered(self, Self::notes, |act| act.of.root == active.path);
        if self.has_run() {
            self.error = None;
            self.refresh_content(ctx, campaigns, &active.path);
        } else {
            self.reload(active.clone());
        }
    }

    /// The list's body (`ledger_body`), as data: made once for each change of what it is made
    /// from (`LedgerInputs`), and kept by this page until the next one (issue #1048). A frame
    /// where none changed gets the kept data and walks no row. Its revision names that build: a
    /// page keys its own work on the body by it.
    pub fn ledger_data(&mut self, story: &Story<'_>) -> Revised<Arc<Body>> {
        let now = crate::hermetic::now();
        let order = LedgerOrder {
            snapshot: self.snapshot.as_ref().map(|snapshot| snapshot.revision),
            runs: self
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.runs_read.revision()),
            open: self.runs_now().open().cloned(),
            history: story
                .revision
                .map(|(events, sessions, _)| (events, sessions)),
        };
        let inputs = LedgerInputs {
            order,
            loading: self.reading.busy(),
            start_blocked: self.start_blocked(),
            group_blocked: self.draft_dirty().then_some(BLOCKED_BY_DRAFT),
            history_blocked: self.history_blocked,
            history_read: self.history_read.revision(),
            planned: story.revision.map(|(_, _, planned)| planned),
            clock: self.ledger_clock.at(now),
        };
        let clock = inputs.clock;
        if story.revision.is_none() {
            // A story with no sources (a test's fixed lists): nothing can say it is unchanged.
            let names = self.plan_kept().names;
            return Revised::new(Arc::new(self.build_ledger(story, clock, &names).0));
        }
        self.ledger_inputs.set(Some(inputs));
        let key = self.ledger_inputs.revision();
        if let Some(body) = self.ledger.get(key).cloned() {
            return body;
        }
        // Every age word is made at the input's clock, so the words are the ones it keys.
        let names = self.plan_kept().names;
        let (body, until) = self.build_ledger(story, clock, &names);
        self.ledger_clock = crate::encounter_run::WordsClock::new(clock, until);
        let body = self
            .ledger
            .get_or(key, || Revised::new(Arc::new(body)))
            .clone();
        if let Body::Ledger(ledger) = &**body {
            let inputs = self.ledger_inputs.as_ref().expect("the inputs just set");
            self.ledger_search.sync(ledger, &inputs.order);
        }
        body
    }

    /// The rows the list's search keeps for `words` (`LedgerSearch`): kept by the words and the
    /// index's revision, so a frame where neither changed does no search work.
    pub fn ledger_search(&mut self, words: &str) -> Revised<Arc<LedgerFound>> {
        self.ledger_search.found(words)
    }

    /// The ledger's data, with its age words made at `now`, and the time the first of them
    /// changes (`None`: none does).
    fn build_ledger(
        &self,
        story: &Story<'_>,
        now: u64,
        names: &splat_session_records::encounters::PlanNames,
    ) -> (Body, Option<u64>) {
        if self.reading.busy() && self.snapshot.is_none() {
            return (Body::Reading, None);
        }
        let loading = self.reading.busy();
        let start_blocked = self.start_blocked();
        let group_blocked = self.draft_dirty().then_some(BLOCKED_BY_DRAFT);
        let history_blocked = self.history_blocked;
        let runs = self.runs_now();
        let live = runs.open().cloned();
        let Some(snapshot) = &self.snapshot else {
            return (Body::Nothing, None);
        };
        let issues = snapshot.issues.clone();
        if snapshot.templates.is_empty()
            && runs.all().next().is_none()
            && snapshot.unread_files.is_empty()
            && snapshot.groups.is_empty()
        {
            return (Body::Empty { issues }, None);
        }
        let sessions = (story.sessions)();
        let told = history::Told::new(story.events, &sessions);
        let mut page = history::arrange(&snapshot.templates, runs.rows(), runs.open(), &told);
        page.runs_unread = snapshot.runs_unread.as_ref();
        let mut until = Soonest::default();
        let in_progress = in_progress_rows(
            &page,
            &snapshot.templates,
            live.as_ref(),
            (&told, now, &mut until),
            (start_blocked, loading),
        );
        let in_progress_reason = page
            .runs_unread
            .map(|fault| fault.list_words(false).to_owned());
        let ready = ready_rows(
            &page,
            snapshot,
            &runs,
            live.as_ref(),
            (start_blocked, story.planned, names),
        );
        let groups = group_sets(snapshot, group_blocked);
        let read = self.history_read.as_ref().map(|read| list::Reading {
            path: &read.path,
            summary: &read.summary,
            not_last: history_blocked,
        });
        let unread: Vec<_> = snapshot.unread_files.values().cloned().collect();
        let history = history_view(
            &page,
            start_blocked,
            live.as_ref(),
            read.as_ref(),
            &unread,
            (now, &mut until),
        );
        let body = Body::Ledger(Box::new(Ledger {
            issues,
            in_progress_order: page.in_progress_order(),
            in_progress,
            in_progress_reason,
            unread,
            played: history
                .sessions
                .iter()
                .any(|(_, rows)| rows.iter().any(|row| row.keep_ready.is_some())),
            ready,
            groups,
            history,
        }));
        (body, until.0)
    }

    /// The list's footer lines (`list_lines`), in the footer's order.
    pub fn list_footer(&mut self, frame: &design::outcome::PaneFrame) -> Vec<Line> {
        let mut messages = design::outcome::Messages::new();
        self.list_lines(&mut messages, frame);
        messages.into_plain()
    }

    /// A press of a footer line's Undo or choice (any of the page's footers). An Undo reaches
    /// only the entry its line showed, by its ticket; one replaced or ended since does nothing.
    pub fn footer_press(
        &mut self,
        ctx: &StateContext,
        press: design::outcome::Press<FooterPress>,
        active: &Campaign,
        campaigns: &Campaigns,
    ) {
        if press.id == FooterPress::ChooseFolder {
            self.wants_run_folder = true;
            return;
        }
        self.editor_press(ctx, press, active, campaigns);
    }
}

/// The soonest time an age word of the ledger changes (`None`: none does).
#[derive(Default)]
struct Soonest(Option<u64>);

impl Soonest {
    /// The words of `(words, until)` (`saved_time`'s pair), with their time noted.
    fn note(&mut self, (words, until): (String, Option<u64>)) -> String {
        self.0 = match (self.0, until) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        };
        words
    }
}

fn in_progress_rows(
    page: &history::Arranged<'_>,
    templates: &Templates,
    live: Option<&SavedRunInfo>,
    (told, now, until): (&history::Told<'_>, u64, &mut Soonest),
    (blocked, loading): (Option<&'static str>, bool),
) -> Vec<RunRow> {
    let twins = list::Twins::new(&page.in_progress, told);
    page.in_progress
        .iter()
        .map(|run| {
            let open = live.is_some_and(|live| live.id == run.id);
            let template = templates.of(run);
            RunRow {
                target: run.target(),
                path: run.path.clone(),
                name: run.encounter.clone(),
                detail: until.note(list::paused_run_detail(run, &twins, open, told, now)),
                open: open.then(|| list::run_state_word(run, false)),
                edit: template.map(|template| template.path.clone()),
                blocked,
                start_another: template.map(|template| (template.path.clone(), blocked)),
                delete: (!open).then(|| loading.then_some("Still reading this campaign.")),
            }
        })
        .collect()
}

fn ready_rows(
    page: &history::Arranged<'_>,
    snapshot: &Snapshot,
    runs: &super::runs::RunsNow<'_>,
    live: Option<&SavedRunInfo>,
    (blocked, planned, names): (
        Option<&'static str>,
        &splat_session_records::encounters::PlannedIn,
        &splat_session_records::encounters::PlanNames,
    ),
) -> Vec<ReadyRow> {
    let templates = &snapshot.templates;
    page.ready
        .iter()
        .map(|row| {
            let template = row.template;
            let (open, short_reason) = list::ready_reason(runs, row, live);
            let start_blocked = if row.unfinished_run {
                Some(if open {
                    "This fight is open. Choose Back to fight."
                } else {
                    "This fight is unfinished. Resume it in In progress."
                })
            } else if let Some(reason) = template.start_blocked() {
                Some(reason)
            } else {
                blocked
            };
            let detail = list::ready_detail(template).to_owned();
            let line = template
                .summary
                .as_ref()
                .filter(|_| !row.unfinished_run)
                .and_then(|roster| {
                    crate::difficulty::Line::ledger(&template.difficulty, &roster.parts)
                        .fit(|_| true)
                });
            let (detail, form) = match line {
                Some(fitted) => (fitted.lead, fitted.form),
                None => (detail, Vec::new()),
            };
            let difficulty = (!row.unfinished_run).then_some(&template.difficulty);
            let label = BelongsRow::saved_label(templates, template);
            let (planned, plans) =
                planned.links_of(template.id, &template.name, &template.path, names);
            ReadyRow {
                note: groups::Shown::encounter(snapshot, template),
                search_name: label.as_ref().map(|_| template.name.clone()),
                name: label.unwrap_or_else(|| template.name.clone()),
                detail,
                form,
                budgets: difficulty
                    .and_then(|d| d.rating.as_ref())
                    .map(crate::difficulty::Rating::budget_line),
                xp: difficulty
                    .filter(|d| d.unknown == 0 && (d.xp > 0 || d.rating.is_some()))
                    .map(|d| crate::encounter_run::grouped_number(d.xp)),
                difficulty: difficulty.and_then(|d| {
                    d.rating
                        .as_ref()
                        .map(|rating| rating.word.text())
                        .or_else(|| d.missing.as_ref().map(crate::difficulty::Missing::short))
                }),
                start_blocked,
                short_reason,
                go_to_run: open && short_reason.is_some(),
                planned,
                plans: plans.into(),
                remove_blocked: list::has_saved_run(templates, runs, row)
                    .then_some(list::KEPT_BY_RUNS),
            }
        })
        .collect()
}

fn group_sets(snapshot: &Snapshot, blocked: Option<&'static str>) -> Vec<GroupSet> {
    let row = |group: &crate::encounter_run::RunGroup| GroupRow {
        note: groups::Shown::group(snapshot, group),
        name: group.name.clone(),
        detail: groups::row_detail(group),
        xp: group
            .xp_unknown
            .is_empty()
            .then(|| crate::encounter_run::grouped_number(group.xp)),
        members: group.count_label(),
        summary: group.member_summary(),
        warning: if group.problem.is_some() {
            Some("Cannot join")
        } else {
            (!group.warnings.is_empty()).then_some("Check members")
        },
        blocked,
        faults: group
            .warnings
            .iter()
            .map(|fault| {
                (
                    design::outcome::FaultMessage::<()>::new(fault).into_plain(),
                    fault.kind == splat_content_ui::roster::FaultKind::NotInPackages,
                )
            })
            .collect(),
        problems: group
            .own_problems()
            .into_iter()
            .map(str::to_owned)
            .collect(),
    };
    let mut sets = Vec::new();
    let any: Vec<_> = snapshot.groups.for_any().map(|group| row(group)).collect();
    if !any.is_empty() {
        sets.push(GroupSet {
            title: "For any encounter".to_owned(),
            rows: any,
        });
    }
    for template in snapshot.templates.iter() {
        let own: Vec<_> = snapshot
            .groups
            .for_encounter(template.id)
            .map(|group| row(group))
            .collect();
        if !own.is_empty() {
            let label = BelongsRow::saved_label(&snapshot.templates, template);
            let name = label.as_deref().unwrap_or(&template.name);
            sets.push(GroupSet {
                title: format!("For {name}"),
                rows: own,
            });
        }
    }
    let orphans: Vec<_> = snapshot.groups.orphans().map(|group| row(group)).collect();
    if !orphans.is_empty() {
        sets.push(GroupSet {
            title: groups::ENCOUNTER_DELETED.to_owned(),
            rows: orphans,
        });
    }
    sets
}

fn history_view(
    page: &history::Arranged<'_>,
    blocked: Option<&'static str>,
    live: Option<&SavedRunInfo>,
    read: Option<&list::Reading<'_>>,
    unread: &[crate::encounter_run::UnreadRunFile],
    (now, until): (u64, &mut Soonest),
) -> History {
    if let Some(fault) = page.runs_unread {
        return History {
            unread_folder: true,
            reason: Some(fault.list_words(true).to_owned()),
            sessions: Vec::new(),
        };
    }
    if page.ended_count() == 0 && unread.is_empty() {
        return History {
            unread_folder: false,
            reason: Some("No ended fights yet.".to_owned()),
            sessions: Vec::new(),
        };
    }
    let sessions: Vec<(String, Vec<PastRow>)> = page
        .history
        .iter()
        .map(|session| {
            let runs = session
                .runs
                .iter()
                .map(|past| {
                    let run = past.run;
                    let here = live.is_some_and(|live| live.id == run.id);
                    let read = read
                        .filter(|read| read.path == run.path && Some(read.summary.id) == run.id)
                        .map(|read| {
                            let not_last = read.not_last.map(|reason| {
                                crate::encounter_run::continue_reason(
                                    reason,
                                    past.template.is_some(),
                                )
                                .to_owned()
                            });
                            read_run(read.summary, blocked.filter(|_| !here), not_last)
                        });
                    PastRow {
                        target: run.target(),
                        id: run.id,
                        path: run.path.clone(),
                        name: run.encounter.clone(),
                        label: run.label.clone(),
                        detail: until.note(list::history_detail(past, now)),
                        delete_blocked: here
                            .then_some("Close this fight before deleting its save."),
                        keep_ready: past
                            .template
                            .filter(|template| !template.repeatable)
                            .map(|template| template.id),
                        template: past.template.map(|template| {
                            let start = blocked.or(template.start_blocked());
                            (template.path.clone(), start)
                        }),
                        continue_blocked: blocked.filter(|_| !here),
                        read,
                    }
                })
                .collect();
            (session.label.to_owned(), runs)
        })
        .collect();
    History {
        unread_folder: false,
        reason: None,
        sessions,
    }
}

fn read_run(
    summary: &crate::encounter_run::FightSummary,
    blocked: Option<&'static str>,
    not_last: Option<String>,
) -> ReadRun {
    let muted = crate::design::colors().muted;
    let rows = summary
        .rows
        .iter()
        .map(|row| {
            let hp = row.hp.map_or_else(|| "?".to_owned(), |hp| hp.to_string());
            let max = row
                .max_hp
                .map_or_else(|| "?".to_owned(), |hp| hp.to_string());
            let conditions = row
                .conditions
                .iter()
                .map(|c| c.words())
                .collect::<Vec<_>>()
                .join(", ");
            let rest = [
                design::hp_word(row.hp, row.max_hp)
                    .map(|(icon, word, color)| (format!("{icon}\u{a0}{word}"), color)),
                (!row.present).then(|| ("Absent".to_owned(), muted)),
                row.concentration
                    .then(crate::encounter_run::view::concentration_mark),
                (!conditions.is_empty()).then_some((conditions, muted)),
            ]
            .into_iter()
            .flatten()
            .collect();
            FinalRow {
                name: row.name.clone(),
                hp: format!("HP {}", crate::combat_sync::fraction(hp, max)),
                temp: (row.temporary_hp > 0)
                    .then(|| format!("{} +{}", icons::TEMP_HP, row.temporary_hp)),
                rest,
            }
        })
        .collect();
    ReadRun {
        id: summary.id,
        end_reason: summary.end_reason.clone(),
        not_last,
        continue_blocked: blocked,
        rows,
        log: summary.log.clone(),
    }
}

// ------------------------------------------------------------------------------------------------
// The encounter editor

/// A press in an editor's head: its back link, Discard, Save, or the run's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadAct {
    Back,
    Discard,
    Save,
    /// Start fight (or Resume an unfinished run), saving first when the draft has changes.
    Start {
        save: bool,
    },
    /// `Start another fight` beside an unfinished run.
    StartAnother {
        save: bool,
    },
}

/// The editor's back line: the link's words, its accessible name, and the draft that holds it
/// (its long and short reasons).
pub struct BackLine {
    pub word: &'static str,
    pub name: &'static str,
    pub held: Option<(&'static str, &'static str)>,
}

/// The encounter editor, as data.
pub struct EditorView {
    pub draft: Uuid,
    pub name: String,
    pub back: BackLine,
    pub save_primary: bool,
    pub save_blocked: Option<String>,
    pub start_word: &'static str,
    pub start_reserve: &'static str,
    pub start_blocked: Option<String>,
    pub start_hint: &'static str,
    /// `Start another fight` beside an unfinished fight, with its reason.
    pub start_another: Option<Option<String>>,
    /// The save row's state and when to offer Discard.
    pub state: crate::design::save_row::SaveWord,
    pub discard: Option<Option<&'static str>>,
    /// The unfinished run's state, at the row's end.
    pub run_state: Option<String>,
    /// A paused fight keeps the roster it started with.
    pub resume_help: Option<&'static str>,
    /// The campaign is still being read: the panes wait.
    pub reading: bool,
}

/// A note belongs to a draft, including while a removed group's Undo holds it.
/// The file id stays the same across a reload. The draft owner changes.
pub struct NoteField {
    pub owner: Uuid,
    pub watch: KeyWatch,
    pub file: crate::lookup::NoteFile,
    pub snapshot: splat_content_ui::note_editor::history::Snapshot,
}

impl NoteField {
    pub(super) fn new(
        owner: &results_key::ResultsKey,
        id: Uuid,
        path: &str,
        body: &NoteBody,
    ) -> Self {
        Self {
            owner: owner.id(),
            watch: owner.watch(),
            file: crate::lookup::NoteFile::new(id, path),
            snapshot: body.snapshot(),
        }
    }
}

/// The roster column, as data.
pub struct RosterView {
    pub count: usize,
    /// The difficulty after the heading: its form's parts (each with whether it is the word),
    /// and the party's budgets on hover.
    pub difficulty: Vec<(String, bool)>,
    pub unknown_xp: bool,
    pub budgets: Option<String>,
    pub rows: Vec<RosterRow>,
    /// Unread roster rows after the last row.
    pub faults_after: Vec<String>,
    /// The sync option, when the campaign is linked to D&D Beyond.
    pub sync: Option<SyncView>,
    pub repeatable: bool,
    pub loot: LootView,
    pub notes: NoteField,
}

/// A roster row's menu choice that copies a package creature into the campaign to change it.
pub const MAKE_IT_YOURS: &str = "Make it yours";
/// A roster row's menu choice that opens the campaign's own creature to change it in place.
pub const EDIT_OWN_CREATURE: &str = "Edit creature";

pub struct RosterRow {
    pub creature: Option<Uuid>,
    /// The side in play, including a change to the side.
    pub side: String,
    pub level: Option<u64>,
    pub key: String,
    pub index: usize,
    pub name: String,
    /// How many of its creature the row brings to a fight (the Roster's Count).
    pub count: u64,
    pub rejected_count: Option<String>,
    pub can_repeat: bool,
    pub extra_character: bool,
    /// The row's unread roster rows above it (`Line N: …`).
    pub faults_before: Vec<String>,
    /// The second line's parts: words, colour, and whether it is the Bloodied state.
    pub parts: Vec<(String, crate::design::Color, bool)>,
    /// A missing or unreadable creature: the fault's icon, colour and the duplicate's hover.
    pub missing: Option<(&'static str, crate::design::Color, Option<String>)>,
    /// The change link's words (`Changed · …`), while the row is closed.
    pub changed: Option<String>,
    pub open: bool,
    /// `Open in World` or `Open in Library` for an unreadable note, with its path.
    pub repair: Option<(&'static str, PathBuf)>,
    /// `Edit`, or `Replace…` for a missing creature.
    pub edit_word: &'static str,
    /// The row's creature edit in its menu, by the one case it is: `Make it yours` copies a
    /// package creature into the campaign; `Edit creature` opens the campaign's own in place.
    pub make_yours: Option<&'static str>,
    /// The row's creature has no XP (`difficulty::creature_xp`): `XP not known` with `Set CR`,
    /// whose hover is these words (which file, and what Set CR does).
    pub set_cr: Option<String>,
    pub first: bool,
    pub last: bool,
    pub form: Option<RowForm>,
}

/// A malformed count can be reduced even when the creature cannot be repeated.
fn count_limit(count: u64, can_repeat: bool) -> u64 {
    if can_repeat {
        content::encounter_group::MAX_COUNT
    } else {
        count
    }
}

impl RosterRow {
    pub fn max_count(&self) -> u64 {
        count_limit(self.count, self.can_repeat)
    }

    pub fn party(&self) -> bool {
        row_count::is_party(&self.side)
    }

    /// The Count control already shows the number. Only a missing row has no control.
    pub fn title(&self) -> String {
        if self.count > 1 && self.missing.is_some() {
            format!("{} × {}", self.count, self.name)
        } else {
            self.name.clone()
        }
    }
}

/// An open row's fields.
pub struct RowForm {
    pub side: String,
    pub sides: Vec<String>,
    pub group: String,
    /// `Starting HP` and `Temp HP`: on with a value, or off; none while D&D Beyond decides them.
    pub values: Vec<StartingValue>,
    pub help: &'static str,
}

pub struct StartingValue {
    pub field: &'static str,
    pub label: &'static str,
    pub value: Option<i64>,
    pub initial: Option<i64>,
    pub rejected: Option<String>,
}

pub struct SyncView {
    pub on: bool,
    pub line: Option<String>,
    pub connect: bool,
    pub help: &'static str,
}

pub struct LootView {
    /// A fresh read starts a new list, even when only the notes changed.
    pub owner: Uuid,
    /// The note's Loot section holds more than a list: the field does not own it.
    pub owned: bool,
    pub lines: Vec<String>,
}

/// Add participants, as data.
pub struct AddView {
    pub has_unavailable: bool,
    /// The roster these results add to: the page's, handed back to each Add and drop.
    pub roster: Roster,
    pub party: PartyButton,
    pub adding_to: Option<String>,
    pub targets: Vec<(Uuid, String, bool)>,
    pub search: String,
    pub filter: Filter,
    pub sort: ResultSort,
    pub results: Arc<Vec<ResultRow>>,
    /// No result matches as typed: the close names say so.
    pub close_names: bool,
}

/// The party's line above the search: `Add party`, or `Party in roster`.
pub enum PartyButton {
    Add {
        blocked: Option<&'static str>,
    },
    InRoster,
    /// A group: party members go on an encounter's roster.
    None,
}

/// A search result.
#[derive(Clone)]
pub struct ResultRow {
    pub id: Uuid,
    pub party: bool,
    pub can_repeat: bool,
    pub name: String,
    pub detail: String,
    pub hp_missing: bool,
    pub source: Option<String>,
    pub in_roster: bool,
    pub unavailable: Option<String>,
}

impl ResultRow {
    pub(super) fn of(creature: &Creature, in_roster: bool) -> Self {
        Self {
            id: creature.id,
            party: creature.party,
            can_repeat: creature.can_repeat(),
            name: creature.name.clone(),
            detail: creature.detail.clone(),
            hp_missing: creature.hp_missing,
            source: creature.source.clone(),
            in_roster,
            unavailable: creature.unavailable.clone(),
        }
    }
}

/// A key or menu moves one place. A drag lands at the other row's position.
/// Resolve both identities against the current draft before moving anything.
#[derive(Clone, Copy, Debug)]
pub enum RowMove<T> {
    Up,
    Down,
    Onto(T),
}

impl<T> RowMove<T> {
    pub(super) fn apply<R>(
        self,
        rows: &mut [R],
        from: usize,
        matches: impl Fn(&R, &T) -> bool,
    ) -> Option<usize> {
        let to = match self {
            Self::Up => from.checked_sub(1)?,
            Self::Down if from + 1 < rows.len() => from + 1,
            Self::Down => return None,
            Self::Onto(target) => rows.iter().position(|row| matches(row, &target))?,
        };
        if from < to {
            rows[from..=to].rotate_left(1);
        } else if from > to {
            rows[to..=from].rotate_right(1);
        } else {
            return None;
        }
        Some(to)
    }
}

/// A change to the roster from a row's menu.
#[derive(Clone, Debug)]
pub enum RosterAct {
    Remove,
    Duplicate,
    Move(RowMove<String>),
}

impl Draft {
    /// A roster change from a row's menu (`Encounters::roster`). `name` is the name the row
    /// shows: a removal keeps it, with the row, for its Undo.
    fn roster_act(
        &mut self,
        i: usize,
        act: RosterAct,
        snapshot: Option<&Snapshot>,
    ) -> Option<String> {
        let roster = &mut self.setup.roster;
        let slot = roster.get(i)?;
        let name = snapshot.map_or_else(
            || roster_name(slot, None, &BTreeMap::new()),
            |snapshot| shown_row_name(slot, snapshot),
        );
        let place = undo::Beside::at(roster, i);
        match act {
            RosterAct::Remove => {
                let after = roster.remove(i);
                let uses = |key: &&Value| key.as_str().is_some_and(|side| after.uses_side(side));
                let sides = self.setup.sides.iter().filter(|(key, _)| uses(key));
                let sides = sides
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                let how = undo::How::Remove(place);
                let items = vec![undo::ItemAct { after, how }];
                let said = Says::Removed(name);
                self.new_results.push(RowDid::Roster { items, sides, said });
                None
            }
            RosterAct::Duplicate => {
                let mut slot = slot.repeatable(snapshot)?.clone();
                slot.key = format!("actor_{}", Uuid::new_v4().simple());
                slot.rejected = Default::default();
                let said = Says::Added(Addition::Named(name));
                let how = undo::How::Add;
                let item = undo::ItemAct {
                    after: slot.clone(),
                    how,
                };
                self.new_results.push(RowDid::roster(said, vec![item]));
                roster.insert(i + 1, slot);
                Some(roster[i + 1].key.clone())
            }
            RosterAct::Move(movement) => {
                let to = movement.apply(roster, i, |slot, key| slot.key == *key)?;
                let how = undo::How::Move(place);
                let item = undo::ItemAct {
                    after: roster[to].clone(),
                    how,
                };
                self.new_results
                    .push(RowDid::roster(Says::Moved(name), vec![item]));
                Some(roster[to].key.clone())
            }
        }
    }

    /// Every side a row names is one of the encounter's sides.
    pub(super) fn keep_sides(&mut self) {
        self.setup.include_sides(&Sides::default());
    }
}

impl Setup {
    /// A preview uses the same side declarations, counts and changes as Add.
    /// Only rows that actually join the roster need a new identity.
    fn include_group(&mut self, group: &RunGroup, key: impl Fn() -> String) {
        for member in &group.members {
            let side = member.overrides.side.as_deref().unwrap_or(&group.side);
            let party = row_count::is_party(side);
            for _ in 0..if party { member.count } else { 1 } {
                let slot = self.add_slot(member.entry.id, false, key());
                slot.side.clone_from(&group.side);
                slot.count = if party {
                    RowCount::ONE
                } else {
                    RowCount::new(member.count)
                };
                slot.overrides = member.overrides.to_mapping();
            }
        }
        self.include_sides(&group.sides);
    }

    fn include_sides(&mut self, group: &Sides) {
        for slot in &self.roster {
            for name in [slot.side.as_str(), slot.side_now()] {
                sides::include(&mut self.sides, name, group);
            }
        }
    }
}

impl Encounters {
    /// The open encounter's unfinished run, if it has one.
    pub(super) fn unfinished_run(&self) -> Option<SavedRunInfo> {
        let draft = self.draft.as_ref()?;
        self.runs_now()
            .unfinished_for(draft.id, &draft.saved_name)
            .cloned()
    }

    /// A press in the encounter editor's head (`editor_view`). True when the editor closed.
    pub fn editor_head_act(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        modules: &[Module],
        act: HeadAct,
    ) -> bool {
        match act {
            HeadAct::Back => {
                self.clear_notice();
                self.draft = None;
                self.message = None;
                self.error = None;
                self.creature = None;
                self.wants_session = std::mem::take(&mut self.from_session);
                self.plan_on_save = false;
                true
            }
            HeadAct::Discard => self.discard_draft(active),
            HeadAct::Save => {
                self.save_draft(ctx, active, modules);
                false
            }
            HeadAct::Start { save } | HeadAct::StartAnother { save } => {
                let unfinished = self.unfinished_run();
                if save {
                    self.save_draft(ctx, active, modules);
                }
                if self.draft_dirty() {
                    return false;
                }
                match (act, &unfinished) {
                    // This encounter's own fight is the open one: the DM goes back to it.
                    (HeadAct::Start { .. }, Some(run)) if self.open_run_is(run) => {
                        self.go_to_run = Some(RunEntry::Return);
                        self.error = None;
                    }
                    (HeadAct::Start { .. }, Some(run)) => self.open_saved_run(&run.path, active),
                    _ => self.open_run(active, modules),
                }
                // A fight started from the session goes back there, not to this editor.
                if self.from_session.is_some() && self.run.is_some() && !self.has_staged() {
                    self.draft = None;
                    self.from_session = None;
                    if self.go_to_run == Some(RunEntry::Open) {
                        self.go_to_run = Some(RunEntry::FromSession);
                    }
                    return true;
                }
                false
            }
        }
    }

    /// The encounter editor's head and save row (`editor_view`), as data, with the frame's
    /// checks that the editor makes before it draws: Save's refusal for Ctrl+S, the
    /// encounter's groups read once, and the last refusal checked again.
    pub fn editor_frame(&mut self, active: &Campaign) -> Option<EditorView> {
        // After a load in progress, so that a group just saved is among them.
        if !self.reading.busy()
            && let (Some(snapshot), Some(draft)) = (&self.snapshot, self.draft.as_mut())
            && !draft.groups_read
        {
            draft.read_groups(&active.path, snapshot);
        }
        // A frame here follows an input (GPUI draws on a change), so the edit epoch moves.
        self.refresh_validation_error(true);
        let no_names = BTreeMap::new();
        let names = self
            .snapshot
            .as_ref()
            .map(|snapshot| &snapshot.known_creature_names)
            .unwrap_or(&no_names);
        let dirty = self.encounter_dirty();
        let creature_dirty = self.creature_dirty();
        // An ended run closes at Start; only one that goes on blocks it (`open_fight`).
        let open_fight = self.open_fight();
        let run_blocks = open_fight == super::OpenFight::Going;
        let refused = match &self.error {
            Some(super::EditorMessage::Refused(invalid)) => Some(invalid.clone()),
            _ => None,
        };
        let loading = self.reading.busy();
        let unfinished = self.unfinished_run();
        // The open run is this encounter's own: Start takes the DM to it, and nothing waits.
        let own_open = unfinished.as_ref().is_some_and(|run| self.open_run_is(run));
        let draft = self.draft.as_ref()?;
        let roster_reason = Entry::parse(&draft.path, &draft.source)
            .ok()
            .and_then(|entry| roster_fault_reason(&draft.path, &roster_faults(&entry, names)));
        let pending_move = draft.pending_move.clone();
        let empty_group = draft.empty_group_reason();
        let roster_empty = draft.setup.roster.is_empty();
        let draft_origin = draft.origin;
        let (draft_id, name) = (draft.id, draft.name.clone());
        let groups = self.owned_groups_diagnosis();
        let own = refused.as_ref().map(Invalid::diagnosis);
        let missing_origins = [
            groups.origin,
            own.as_ref()
                .filter(|own| own.only_incomplete())
                .map(|_| draft_origin),
        ];
        let origin = if missing_origins.contains(&Some(design::save_row::DraftOrigin::Saved)) {
            design::save_row::DraftOrigin::Saved
        } else if missing_origins.contains(&Some(design::save_row::DraftOrigin::New)) {
            design::save_row::DraftOrigin::New
        } else {
            draft_origin
        };
        let found = groups
            .found
            .clone()
            .and(
                roster_reason
                    .clone()
                    .map_or_else(design::save_row::Diagnosis::valid, unread_rows_found),
            )
            .and(own.unwrap_or_else(design::save_row::Diagnosis::valid));
        let changed = if dirty {
            design::memo::Changed::Yes
        } else {
            design::memo::Changed::No
        };
        let primary = design::save_row::Primary::Draft;
        let mut state = design::DraftState::new(origin, changed, primary)
            .locks_campaign()
            .check_when_changed(found);
        if self.message.is_some() {
            state = state.just_saved();
        }
        self.save_refused = dirty && (!state.can_save() || pending_move.is_some());
        let head = design::EditorHead::new(
            design::EditorKind::Encounter {
                from_session: self.from_session.is_some(),
            },
            &*self,
        );
        let (word, back_name) = head.back_words();
        let start_blocked = roster_reason
            .as_deref()
            .or(empty_group.as_deref())
            .or(run_blocks
                .then_some(BLOCKED_BY_RUN)
                .or(creature_dirty.then_some(BLOCKED_BY_CREATURE))
                .or(loading.then_some(STILL_READING))
                .or(roster_empty.then_some(ADD_PARTICIPANTS_FIRST)));
        let start_blocked: Option<String> = start_blocked.map(str::to_owned);
        let run_state = unfinished.as_ref().map(|run| {
            list::run_state_word(
                run,
                self.run
                    .as_ref()
                    .and_then(|open| open.path())
                    .is_none_or(|path| path != run.path),
            )
        });
        let follows = self
            .run
            .as_ref()
            .and_then(crate::encounter_run::Run::source)
            .is_some_and(|source| source == draft_id);
        let setup = own_open
            && self.run.as_ref().is_some_and(|run| {
                matches!(
                    run.state().phase,
                    splat_campaign::encounter_run::Phase::Setup
                )
            });
        Some(EditorView {
            draft: draft_id,
            name,
            back: BackLine {
                word,
                name: back_name,
                held: head.held_by().map(|draft| self.held_reason(draft)),
            },
            save_primary: matches!(state.save_weight(), design::save_row::SaveWeight::Primary),
            save_blocked: pending_move
                .clone()
                .or_else(|| state.save_blocked().map(str::to_owned)),
            // Its press saves a changed draft first, and its word says so.
            start_reserve: if setup {
                "Save and return to setup"
            } else if own_open {
                "Save and return to fight"
            } else if unfinished.is_some() {
                "Save and resume"
            } else {
                "Save and start"
            },
            start_word: if setup && dirty {
                "Save and return to setup"
            } else if setup {
                "Back to setup"
            } else if own_open && dirty {
                "Save and return to fight"
            } else if own_open {
                BACK_TO_FIGHT
            } else if unfinished.is_some() && dirty {
                "Save and resume"
            } else if unfinished.is_some() {
                RESUME_FIGHT
            } else if dirty {
                "Save and start"
            } else {
                START_FIGHT
            },
            start_blocked: if pending_move.is_some() {
                pending_move.clone()
            } else if own_open {
                creature_dirty.then(|| BLOCKED_BY_CREATURE.to_owned())
            } else if unfinished.is_some() {
                run_blocks
                    .then_some(BLOCKED_BY_RUN)
                    .or(creature_dirty.then_some(BLOCKED_BY_CREATURE))
                    .or(loading.then_some(STILL_READING))
                    .map(str::to_owned)
            } else {
                start_blocked.clone()
            },
            start_hint: if own_open {
                "Return to the open fight."
            } else if unfinished.is_some() {
                "Resume this fight."
            } else if open_fight == super::OpenFight::Ended {
                super::CLOSES_ENDED_RUN
            } else {
                "Start a fight from this encounter."
            },
            start_another: unfinished.as_ref().map(|_| pending_move.or(start_blocked)),
            state: state.word(),
            discard: (state.discard_shown() || self.has_staged())
                .then(|| creature_dirty.then_some(BLOCKED_BY_CREATURE)),
            run_state,
            resume_help: unfinished.as_ref().map(|_| {
                if follows {
                    "Save updates this fight’s read-aloud text and notes. Roster changes apply to the next fight."
                } else {
                    "Roster changes and notes apply to the next fight."
                }
            }),
            reading: self.snapshot.is_none(),
        })
    }

    /// The encounter editor's footer (`editor_lines`), in the footer's order.
    pub fn editor_footer(
        &mut self,
        frame: &design::outcome::PaneFrame,
        root: &std::path::Path,
    ) -> Vec<Line> {
        let dirty = self.encounter_dirty();
        let groups = self.owned_groups_diagnosis();
        let groups_reason = groups.footer.zip(groups.cause).filter(|_| dirty);
        let unread = self.unread_rows();
        let mut messages = design::outcome::Messages::new();
        self.editor_lines(&mut messages, frame, root, groups_reason, unread);
        messages.into_plain()
    }

    /// The roster column (`roster_column`), as data.
    pub fn roster_view(
        &mut self,
        ctx: &StateContext,
        party: &Party,
        linked: bool,
    ) -> Option<RosterView> {
        let difficulty = self.draft_difficulty();
        let snapshot = self.snapshot.as_ref()?;
        let draft = self.draft.as_ref()?;
        let names = &snapshot.known_creature_names;
        let faults = Entry::parse(&draft.path, &draft.source)
            .map(|entry| roster_faults(&entry, names))
            .unwrap_or_default();
        let live = linked.then_some(party).filter(|_| draft.setup.combat_sync);
        let sides: Vec<String> = draft
            .setup
            .sides
            .keys()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let count = draft.setup.roster.len();
        let copy_target = self
            .creature
            .as_ref()
            .and_then(|editor| editor.copy.as_ref())
            .map(|copy| copy.destination(draft));
        let mut characters = BTreeSet::new();
        let replacing = self
            .current_start_refusal()
            .and_then(RefusedStart::replacement)
            .is_some();
        let rows: Vec<_> = draft
            .setup
            .roster
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let mut row = roster_row(
                    ctx,
                    (i, count),
                    slot,
                    snapshot,
                    live,
                    self.expanded.as_deref() == Some(slot.key.as_str()),
                    &sides,
                    faults
                        .iter()
                        .filter(|fault| fault.before == i)
                        .map(RosterFault::words)
                        .collect(),
                );
                if replacing
                    && row.missing.is_some()
                    && row.repair.is_none()
                    && let Some((words, _, _)) = row.parts.last_mut()
                {
                    "Missing creature".clone_into(words);
                }
                if let Some(creature) = slot
                    .definition(&snapshot.catalogue)
                    .and_then(|entry| snapshot.creature_by_id(entry.id))
                    && creature.repeated_character(slot, &mut characters)
                {
                    row.extra_character = true;
                    row.faults_before.push(if slot.count() > 1 {
                        format!(
                            "Set the count for {} to 1. A character can only join once.",
                            row.name
                        )
                    } else {
                        format!(
                            "{} is already in this fight. Remove the extra row.",
                            row.name
                        )
                    });
                }
                if copy_target == Some(CopyTarget::Row(i)) {
                    row.parts
                        .insert(0, ("Copy goes here".to_owned(), colors().accent, false));
                }
                row
            })
            .collect();
        let (form, budgets) = match difficulty.as_deref() {
            Some(difficulty) if difficulty.unknown > 0 => (
                vec![(
                    format!(
                        "{} · {}",
                        crate::difficulty::xp_words(difficulty.xp),
                        if difficulty.unknown == 1 {
                            "1 creature has unknown XP".to_owned()
                        } else {
                            format!("{} creatures have unknown XP", difficulty.unknown)
                        }
                    ),
                    false,
                )],
                None,
            ),
            Some(difficulty) => (
                crate::difficulty::Line::roster(difficulty, crate::difficulty::Summary::default())
                    .fit(|_| true)
                    .map(|fitted| fitted.form)
                    .unwrap_or_default(),
                difficulty
                    .rating
                    .as_ref()
                    .map(crate::difficulty::Rating::budget_line)
                    .or_else(|| {
                        difficulty
                            .missing
                            .as_ref()
                            .and_then(|missing| missing.words())
                    }),
            ),
            None => (Vec::new(), None),
        };
        let sync = linked.then(|| {
            let on = draft.setup.combat_sync;
            let line = on
                .then(|| {
                    let sheets: Vec<_> = draft
                        .setup
                        .roster
                        .iter()
                        .filter_map(|slot| slot_sheet(slot, snapshot, party))
                        .collect();
                    crate::party::party_line(&sheets, party.connected())
                })
                .flatten()
                .or_else(|| (!on).then(|| "Nothing in this encounter reaches D&D Beyond.".to_owned()));
            SyncView {
                on,
                line,
                connect: on && !party.connected(),
                help: if on {
                    "The party starts with the HP and conditions on their sheets. When connected, the fight and D&D Beyond stay matched."
                } else {
                    "The party starts from their saved copies and the starting values here. To sync a fight, select Start combat sync during the fight."
                },
            }
        });
        Some(RosterView {
            count: rows
                .iter()
                .filter(|row| !row.extra_character)
                .map(|row| row.count as usize)
                .sum(),
            difficulty: form,
            unknown_xp: difficulty.as_ref().is_some_and(|value| value.unknown > 0),
            budgets,
            rows,
            faults_after: faults
                .iter()
                .filter(|fault| fault.before >= count)
                .map(RosterFault::words)
                .collect(),
            sync,
            repeatable: draft.setup.repeatable,
            loot: LootView {
                owner: draft.results_key.id(),
                owned: draft.loot_owned,
                lines: draft.loot.clone(),
            },
            notes: NoteField::new(&draft.results_key, draft.id, &draft.path, &draft.body),
        })
    }

    /// Change the open encounter draft (its name, options, a row's fields), then keep
    /// its sides whole. A row's act that no longer stands ends.
    pub fn edit_draft(&mut self, edit: impl FnOnce(&mut DraftEdit<'_>)) {
        if let Some(draft) = self.draft.as_mut() {
            edit(&mut DraftEdit(draft, self.snapshot.as_ref()));
            draft.keep_sides();
            design::results::undo::changed(self, Self::rows);
        }
    }

    /// A roster change from a row's menu.
    pub fn roster_act(&mut self, key: &str, act: RosterAct) {
        if let Some(draft) = self.draft.as_mut()
            && let Some(index) = draft.slot_index(key)
        {
            self.row_focus = draft.roster_act(index, act, self.snapshot.as_ref());
            draft.keep_sides();
        }
    }

    /// A row's Edit: its fields open, or close when open.
    pub fn toggle_row(&mut self, key: &str) {
        self.expanded = if self.expanded.as_deref() == Some(key) {
            None
        } else {
            Some(key.to_owned())
        };
    }

    /// A row's `Make it yours`: a copy of its creature in this campaign.
    pub fn make_yours(&mut self, key: &str, active: &Campaign) {
        self.make_it_yours(key, forms::CreatureField::Hp, active);
    }

    /// A row's `Set CR` (its creature has no XP): the creature opens beside the roster, as
    /// `Make it yours` opens it (a package creature opens as a draft of a campaign copy, which its
    /// Save writes), with its CR taking the keyboard.
    pub fn set_cr(&mut self, key: &str, active: &Campaign) {
        self.make_it_yours(key, forms::CreatureField::Cr, active);
    }

    /// What `roster` takes now (`AddTo`); `None` when its draft is not open.
    fn add_to(&self, roster: Roster) -> Option<AddTo<'_>> {
        let snapshot = self.snapshot.as_ref()?;
        Some(match roster {
            Roster::Encounter => {
                let draft = self.draft.as_ref()?;
                let group = draft.adds_to_group();
                AddTo {
                    snapshot,
                    roster: (!group).then_some(draft),
                    unlinked: group,
                }
            }
            Roster::Group => {
                self.group_draft.as_ref()?;
                AddTo {
                    snapshot,
                    roster: None,
                    unlinked: true,
                }
            }
        })
    }

    /// Both the picker and Lookup use the card order to distinguish identical names.
    fn add_targets(&self) -> Vec<(Uuid, String, bool)> {
        let Some(draft) = &self.draft else {
            return Vec::new();
        };
        let mut names = std::collections::HashSet::new();
        let mut repeated = std::collections::HashSet::new();
        for group in &draft.groups {
            let name = splat::content::links::fold(group.title());
            if !names.insert(name.clone()) {
                repeated.insert(name);
            }
        }
        draft
            .groups
            .iter()
            .enumerate()
            .map(|(at, group)| {
                let name = group.title();
                let label = if name.is_empty() {
                    format!("Group {}", at + 1)
                } else if repeated.contains(&splat::content::links::fold(name)) {
                    format!("Group {} · {name}", at + 1)
                } else {
                    name.to_owned()
                };
                (
                    group.id(),
                    label,
                    draft.add_to.as_deref() == Some(group.path()),
                )
            })
            .collect()
    }

    /// Add participants (`add_pane`) of `roster`, as data: the encounter's, or Add creatures in
    /// the group editor (every creature no NPC links, none on a roster). The ranking is kept
    /// until its key changes.
    pub fn add_view(&mut self, roster: Roster, filter: Filter) -> Option<AddView> {
        let snapshot = self.snapshot.as_ref()?;
        let targets = match roster {
            Roster::Encounter => self.add_targets(),
            Roster::Group => Vec::new(),
        };
        let (party, adding_to, on_roster) = match roster {
            Roster::Encounter => {
                let draft = self.draft.as_mut()?;
                let party = draft.party_button(snapshot);
                let has_groups = !draft.groups.is_empty();
                let target = targets
                    .iter()
                    .find(|(_, _, selected)| *selected)
                    .map(|(_, label, _)| label.clone());
                let on_roster = target.is_none().then_some(&*draft);
                (
                    party,
                    has_groups.then(|| target.unwrap_or_else(|| "the roster".into())),
                    on_roster,
                )
            }
            Roster::Group => {
                self.group_draft.as_ref()?;
                (PartyButton::None, None, None)
            }
        };
        let list = snapshot.search_list(on_roster.is_none());
        let key = SearchKey {
            list: list.revision,
            unlinked: list.unlinked,
            query: self.search.to_lowercase(),
            filter: filter.clone(),
            sort: self.result_sort,
        };
        if self.search_ranked.as_ref().is_none_or(|kept| {
            kept.key != key
                || on_roster.is_some_and(|draft| {
                    !draft.roster_entries(&snapshot.catalogue).eq(kept
                        .on_roster
                        .iter()
                        .map(|(id, name)| (*id, name.as_deref())))
                })
        }) {
            self.search_ranked = Some(SearchRanked::rank(
                key,
                list,
                on_roster,
                &self.recent_creatures,
            ));
        }
        let ranked = self.search_ranked.as_ref()?;
        Some(AddView {
            has_unavailable: ranked.has_unavailable,
            roster,
            party,
            adding_to,
            targets,
            search: self.search.clone(),
            filter,
            sort: self.result_sort,
            close_names: ranked.as_typed == 0 && !ranked.rows.is_empty(),
            results: ranked.rows.clone(),
        })
    }

    /// Use a stable group identity, even while its card moves or is renamed.
    pub fn add_destination(&self) -> Option<String> {
        self.add_targets()
            .into_iter()
            .find(|(_, _, selected)| *selected)
            .map(|(_, name, _)| name)
    }

    /// The identity and words on a Lookup command while this destination is open.
    pub fn drop_destination(&self, roster: Roster) -> Option<(Uuid, String)> {
        match roster {
            Roster::Encounter => {
                let draft = self.draft.as_ref()?;
                Some(
                    self.add_targets()
                        .into_iter()
                        .find(|(_, _, selected)| *selected)
                        .map_or_else(|| (draft.id, "roster".into()), |(id, name, _)| (id, name)),
                )
            }
            Roster::Group => {
                let group = self.group_draft.as_ref()?;
                let name = group.title();
                Some((
                    group.id(),
                    if name.is_empty() {
                        "group".into()
                    } else {
                        name.to_owned()
                    },
                ))
            }
        }
    }

    pub fn choose_destination(&mut self, group: Option<Uuid>) {
        let Some(draft) = &mut self.draft else { return };
        draft.add_to = match group {
            None => None,
            Some(id) => {
                let Some(target) = draft.groups.iter().find(|group| group.id() == id) else {
                    return;
                };
                Some(target.path().to_owned())
            }
        };
        self.ask_focus_search();
    }

    /// The search's words.
    pub fn set_search(&mut self, words: &str) {
        self.search = words.to_owned();
    }

    pub fn starting_fight_after(&self, id: Uuid) -> Option<String> {
        let draft = self.draft.as_ref()?;
        if draft.adds_to_group() {
            return None;
        }
        Some(self.snapshot.as_ref()?.after_add(&draft.setup, id))
    }

    /// The order of Add participants' results.
    pub fn set_result_sort(&mut self, sort: ResultSort) {
        self.result_sort = sort;
    }

    /// Whether the search asked for the keyboard (after an add); asking ends it.
    pub fn take_focus_search(&mut self) -> bool {
        std::mem::take(&mut self.focus_search)
    }

    /// Enter in the name field: the search takes the keyboard next.
    pub fn ask_focus_search(&mut self) {
        self.show_narrow_pane(NarrowPane::Add);
        self.focus_search = true;
    }

    /// Whether the name field asked for the keyboard (a new draft); asking ends it.
    pub fn take_focus_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_name)
    }

    /// `Add party`: every party member not on the roster yet.
    pub fn add_party(&mut self) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        let missing: Vec<Uuid> = snapshot
            .run_party()
            .iter()
            .map(|c| c.entry.id)
            .filter(|id| draft.roster_position(*id, &snapshot.catalogue).is_none())
            .collect();
        draft.add_rows(super::Addition::Party, |draft| {
            for id in missing {
                draft.add(id, true);
            }
        });
        self.focus_search = true;
    }

    /// A result's `Add`, Enter on the best match, or a drop: to `roster` (in an encounter, to
    /// the group the DM chose or the roster).
    pub fn add_result(&mut self, roster: Roster, id: Uuid) {
        self.add_finder_result(roster, id, false);
    }

    /// The finder menu's explicit alternative to increasing the count.
    pub fn add_separate_row(&mut self, roster: Roster, id: Uuid) {
        self.add_finder_result(roster, id, true);
    }

    fn add_finder_result(&mut self, roster: Roster, id: Uuid, separate: bool) {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        let Some(creature) = snapshot.creature_by_id(id) else {
            return;
        };
        let Some(to) = self.add_to(roster) else {
            return;
        };
        // A menu may still be open after a new read or an edit to the roster.
        if to.check(creature).is_err() || separate && !creature.can_repeat() {
            return;
        }
        // A Lookup drop must not make another participant receive a copy in progress.
        let copying_last = to.roster.is_some_and(|draft| {
            self.creature
                .as_ref()
                .and_then(|form| form.copy.as_ref())
                .is_some_and(|copy| {
                    matches!(copy.destination(draft), CopyTarget::Row(at) if at + 1 == draft.setup.roster.len())
                })
        });
        let party = creature.party;
        let how = if separate || !creature.can_repeat() || copying_last {
            AddAs::Separate
        } else {
            AddAs::More(Some(&snapshot.catalogue))
        };
        match roster {
            Roster::Encounter => {
                let Some(draft) = self.draft.as_mut() else {
                    return;
                };
                draft.add_participant(id, &creature.name, party, creature.npc_stat, how);
            }
            Roster::Group => {
                let Some(group) = self.group_draft.as_mut() else {
                    return;
                };
                group.add_result(id, &creature.name, creature.npc_stat, how);
            }
        }
        if !party && self.recent_creatures.first() != Some(&id) {
            self.recent_creatures.retain(|other| *other != id);
            self.recent_creatures.insert(0, id);
            self.recent_creatures.truncate(12);
            if self.result_sort == ResultSort::Recent {
                self.search_ranked = None;
            }
        }
        self.focus_search = true;
    }

    /// The creature an entry dropped on `roster` adds (`kit::drag::Entry`), and whether it is
    /// the party's copy: that file's creature, when the roster's Add list offers it (`AddTo`).
    /// Read at each step of a drag over the roster: O(1) in the campaign's creatures (the
    /// roster is small; the creatures by id are made at the first drag of a read).
    pub fn drop_adds(
        &self,
        roster: Roster,
        file: &splat_content_ui::lookup::EntryFile,
    ) -> Option<(Uuid, bool)> {
        self.drop_choice(roster, file).ok()
    }

    fn drop_choice(
        &self,
        roster: Roster,
        file: &splat_content_ui::lookup::EntryFile,
    ) -> Result<(Uuid, bool), &str> {
        let to = self.add_to(roster).ok_or("Wait for the roster to load.")?;
        let creature = to.snapshot.creature_of_file(file)?;
        to.check(creature)?;
        Ok((creature.id, creature.party))
    }

    /// An entry dropped on `roster`: the creature of that file, added by the Add list's own
    /// function (`add_result`), when the Add list offers it. Whether it added.
    pub fn add_dropped(
        &mut self,
        roster: Roster,
        file: &splat_content_ui::lookup::EntryFile,
    ) -> bool {
        let Ok((id, _)) = self.drop_choice(roster, file) else {
            let refused = RefusedDrop {
                file: file.clone(),
                group: self.drop_group(roster),
                read: self.snapshot.as_ref().map(|s| s.revision),
            };
            if let Some(line) = self.drop_notice(roster) {
                *line = Some(refused);
            }
            return false;
        };
        self.add_result(roster, id);
        true
    }

    fn drop_notice(&mut self, roster: Roster) -> Option<&mut Option<RefusedDrop>> {
        match roster {
            Roster::Encounter => Some(&mut self.draft.as_mut()?.drop_refusal),
            Roster::Group => Some(&mut self.group_draft.as_mut()?.drop_refusal),
        }
    }

    fn drop_group(&self, roster: Roster) -> Option<String> {
        match roster {
            Roster::Encounter => self.draft.as_ref()?.add_to.clone(),
            Roster::Group => None,
        }
    }

    /// A refusal belongs to this draft and target. Stop showing it when the read
    /// changes or the entry could now land (including after Undo).
    pub(super) fn drop_line(
        &mut self,
        roster: Roster,
        messages: &mut design::outcome::Messages<'_, FooterPress>,
    ) {
        let Some(refused) = self.drop_notice(roster).and_then(Option::take) else {
            return;
        };
        if refused.read == self.snapshot.as_ref().map(|s| s.revision)
            && refused.group == self.drop_group(roster)
            && let Err(why) = self.drop_choice(roster, &refused.file)
        {
            messages.outcome(design::outcome::FaultMessage::new(
                &EncounterFault::Invalid(why.to_owned()),
            ));
            if let Some(line) = self.drop_notice(roster) {
                *line = Some(refused);
            }
        }
    }

    /// Enter in the search: the best match as typed, when it can be added (`creature_search`).
    pub fn add_best_match(&mut self, roster: Roster, results: &[ResultRow], close_names: bool) {
        if self.search.trim().is_empty() || close_names {
            return;
        }
        if let Some(first) = results.first()
            && !first.in_roster
            && first.unavailable.is_none()
        {
            self.add_result(roster, first.id);
        }
    }
}

#[derive(Clone)]
pub(super) struct RefusedDrop {
    file: splat_content_ui::lookup::EntryFile,
    group: Option<String>,
    read: Option<Uuid>,
}

/// The roster a page draws: the encounter's (or the group the DM adds to in it), or the open
/// group's. The page hands it to Add, Enter in the search, the drop mark and the drop, so each
/// acts on the roster on screen; no function picks a draft by itself. Both drafts can be open:
/// a group opened from the Session plan beside an encounter left open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Roster {
    Encounter,
    Group,
}

/// What a roster takes, read from the snapshot and its draft: the one rule for its Add list's
/// rows and for a drop on it (`Encounters::add_to`).
struct AddTo<'a> {
    snapshot: &'a Snapshot,
    /// The encounter's own roster, when the adds go there (not to a group): a party member or
    /// an NPC already in it is `In roster`.
    roster: Option<&'a Draft>,
    /// Only creatures no NPC links: the adds go to a group.
    unlinked: bool,
}

impl AddTo<'_> {
    /// The creature can be added here, as its Add row offers it: in the list, with no fault,
    /// not on the roster already.
    fn check<'a>(&self, creature: &'a Creature) -> Result<(), &'a str> {
        if self.unlinked && creature.linked {
            return Err("A group cannot include a party member or a linked sheet.");
        }
        if let Some(why) = &creature.unavailable {
            return Err(why);
        }
        if self
            .roster
            .is_some_and(|draft| creature.on_roster(draft, &self.snapshot.catalogue))
        {
            return Err("Already in the roster.");
        }
        Ok(())
    }
}

impl Slot {
    /// Recheck the participant at the point of either edit. A menu can outlive a
    /// change of creature, and a change of side does not make a character repeatable.
    fn repeatable(&self, snapshot: Option<&Snapshot>) -> Option<&Self> {
        let snapshot = snapshot?;
        let creature = snapshot.creature_by_id(self.definition(&snapshot.catalogue)?.id)?;
        creature.can_repeat().then_some(self)
    }
}

/// The edits a view makes to the open encounter draft, by name.
pub struct DraftEdit<'a>(&'a mut Draft, Option<&'a Snapshot>);

impl DraftEdit<'_> {
    pub fn name(&mut self, words: &str) {
        self.0.name = words.to_owned();
    }
    pub fn toggle_sync(&mut self) {
        self.0.setup.combat_sync ^= true;
    }
    pub fn toggle_repeatable(&mut self) {
        self.0.setup.repeatable ^= true;
    }
    pub fn loot(&mut self, lines: Vec<String>) {
        self.0.loot = lines;
    }
    fn slot(&mut self, key: &str) -> Option<&mut Slot> {
        let index = self.0.slot_index(key)?;
        self.0.setup.roster.get_mut(index)
    }
    /// A row's side.
    pub fn side(&mut self, key: &str, side: &str) {
        if let Some(slot) = self.slot(key)
            && !side.trim().is_empty()
        {
            slot.side = side.trim().to_lowercase();
        }
    }
    pub fn review_count(&mut self, key: &str, input: &Result<i64, String>) {
        if let Some(value) = self
            .slot(key)
            .and_then(|slot| slot.rejected.edit("count", input))
        {
            self.count(key, u64::try_from(value).unwrap_or(1));
        }
    }

    /// How many of a row's creature come to the fight, from 1 to a group member's most.
    pub(super) fn count(&mut self, key: &str, count: u64) {
        let snapshot = self.1;
        if let Some(slot) = self.slot(key)
            && count <= count_limit(slot.count(), slot.repeatable(snapshot).is_some())
        {
            slot.count = RowCount::new(count);
        }
    }
    /// A row's initiative group; blank removes it.
    pub fn initiative_group(&mut self, key: &str, group: &str) {
        if let Some(slot) = self.slot(key) {
            if group.trim().is_empty() {
                slot.extra.remove("initiative_group");
            } else {
                slot.extra.insert("initiative_group".into(), group.into());
            }
        }
    }
    /// A row's starting value (`hp`, `temporary_hp`): on with a value, or off.
    pub fn value(&mut self, key: &str, field: &str, value: Option<&Result<i64, String>>) {
        if let Some(slot) = self.slot(key) {
            match value {
                Some(input) => {
                    if let Some(value) = slot.rejected.edit(field, input) {
                        slot.initial.insert(field.into(), value.max(0).into());
                    }
                }
                None => {
                    slot.rejected.0.remove(field);
                    slot.initial.remove(field);
                }
            }
        }
    }
}

/// The same side, stat order and warning colours for a group and a roster.
pub(super) fn participant_facts(
    side_now: &str,
    detail: &str,
    hp_missing: bool,
) -> Vec<(String, crate::design::Color, bool)> {
    let side_now = side_now.trim();
    let side_icon = if row_count::is_party(side_now) {
        icons::PARTY
    } else if side_now == "enemies" {
        icons::ENCOUNTERS
    } else {
        icons::GROUP
    };
    let side = design::reader::human_label(side_now);
    let mut parts = vec![(format!("{side_icon} {side}"), colors().muted, false)];
    if !detail.is_empty() {
        for part in detail_parts(detail, hp_missing) {
            parts.push((
                stat_line(part.words),
                part.color(),
                part.words == "Bloodied",
            ));
        }
    }
    parts
}

/// One roster row (`Encounters::roster`), as data.
#[allow(clippy::too_many_arguments)]
fn roster_row(
    ctx: &StateContext,
    (i, count): (usize, usize),
    slot: &Slot,
    snapshot: &Snapshot,
    live: Option<&Party>,
    open: bool,
    sides: &[String],
    faults_before: Vec<String>,
) -> RosterRow {
    let resolved = slot
        .creature
        .as_ref()
        .and_then(|r| snapshot.catalogue.resolve_ref(r).ok());
    let definition = resolved
        .and_then(|id| snapshot.catalogue.entries.get(&id))
        .map(|e| &e.entry);
    let draft = groups::view::editing(&slot.overrides).ok();
    let overrides = draft.as_ref().map(|(values, _)| values);
    let name = groups::preview_name(
        overrides,
        roster_base_name(slot, definition, &snapshot.known_creature_names),
    );
    let stats = overrides
        .filter(|values| !values.is_empty())
        .and_then(|values| values.resolve_for(definition?, &slot.side).ok());
    let missing = definition.is_none();
    let unreadable = slot
        .creature
        .as_ref()
        .and_then(|reference| snapshot.catalogue.unreadable_ref(reference));
    let creature = resolved.and_then(|id| snapshot.creature_by_id(id));
    let synced = live.is_some() && creature.is_some_and(|c| c.synced_sheet());
    let sheet = live
        .zip(creature)
        .and_then(|(party, creature)| party.sheet(creature.character.as_deref()?));
    let (detail, hp_missing) = match (sheet, creature, definition) {
        (Some(record), ..) => (crate::party::SheetNow::of(record).line(), false),
        (_, Some(creature), Some(entry)) => {
            let (mut detail, hp_missing) = groups::shown_detail(entry, creature, stats.as_ref());
            if !synced
                && !slot.initial.is_empty()
                && let Some(max) = max_hp(entry, stats.as_ref())
            {
                let party = creature.member.is_some();
                detail = detail.replacen(
                    &format!("HP {}", starting_hp(max, None, party)),
                    &format!("HP {}", starting_hp(max, Some(&slot.initial), party)),
                    1,
                );
            }
            (detail, hp_missing)
        }
        _ => Default::default(),
    };
    let detail = detail
        .strip_prefix("Party copy · ")
        .map_or_else(|| detail.clone(), str::to_owned);
    let detail = roster_detail(&detail);
    let detail = match creature.and_then(|creature| creature.source.as_deref()) {
        Some(source) => format!("{detail} · {source}"),
        None => detail,
    };
    let side_now = slot.side_now().trim();
    let identity = definition
        .filter(|_| slot.overrides.contains_key("name"))
        .map(|entry| format!(" · as {}", entry.name))
        .unwrap_or_default();
    let changed = definition.is_some_and(|entry| {
        !(slot.overrides.is_empty()
            || slot.overrides.len() == 1 && snapshot.npc_name_for(entry, &slot.overrides).is_some())
    });
    let muted = colors().muted;
    let (fault_icon, fault_color) = missing_creature_mark(unreadable);
    let fault_words = unreadable.map_or(MISSING_CREATURE, |note| {
        if !note.duplicate {
            note.word.as_str()
        } else if crate::world::repair_in_world(&note.path) {
            "Same note in two files"
        } else {
            crate::library::SAME_ENTRY
        }
    });
    let mut parts = participant_facts(side_now, &format!("{detail}{identity}"), hp_missing);
    if missing {
        parts.truncate(1);
        parts.push((fault_words.to_owned(), muted, false));
    }
    let change_word = definition.filter(|_| changed && !open).map(|entry| {
        overrides.map_or_else(
            || "Changed".to_owned(),
            |values| {
                groups::change_words(
                    values,
                    entry,
                    &slot.side,
                    &crate::loot_editor::missing_in(ctx, values.loot.as_deref()),
                )
            },
        )
    });
    let form = (open && !missing).then(|| RowForm {
        side: slot.side.clone(),
        sides: sides.to_vec(),
        group: slot
            .extra
            .get("initiative_group")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        values: if synced {
            Vec::new()
        } else {
            let initial = |field: &str| {
                definition?
                    .fields
                    .get("splat_initial")?
                    .get(field)?
                    .as_i64()
            };
            let hp = definition.and_then(|entry| {
                let (values, pending) = draft.as_ref()?;
                if pending.contains_key("max_hp") {
                    None
                } else if values.max_hp.is_some() {
                    stats.as_ref()?.max_hp
                } else {
                    initial("hp").or_else(|| entry.stat("max_hp").filter(|max| *max > 0))
                }
            });
            [
                ("hp", "Starting HP", hp),
                (
                    "temporary_hp",
                    "Temp HP",
                    Some(initial("temporary_hp").unwrap_or(0)),
                ),
            ]
            .into_iter()
            .map(|(field, label, initial)| StartingValue {
                field,
                label,
                initial,
                rejected: slot.rejected.get(field).map(str::to_owned),
                value: slot
                    .initial
                    .get(field)
                    .and_then(Value::as_i64)
                    .filter(|value| *value >= 0),
            })
            .collect()
        },
        help: if synced {
            "D&D Beyond decides this player’s HP while this encounter syncs."
        } else {
            "Leave a box clear to use the creature’s usual value."
        },
    });
    RosterRow {
        creature: resolved,
        side: side_now.to_owned(),
        level: definition
            .and_then(|entry| snapshot.scale.level(entry))
            .flatten(),
        key: slot.key.clone(),
        index: i,
        name,
        count: slot.count(),
        rejected_count: slot.rejected.get("count").map(str::to_owned),
        can_repeat: creature.is_some_and(Creature::can_repeat),
        extra_character: false,
        faults_before,
        parts,
        missing: missing.then(|| {
            (
                fault_icon,
                fault_color,
                unreadable
                    .filter(|note| note.duplicate)
                    .map(|note| note.word.clone()),
            )
        }),
        changed: change_word,
        open,
        repair: unreadable.map(|note| {
            (
                if crate::world::repair_in_world(&note.path) {
                    "Open in World"
                } else {
                    "Open in Library"
                },
                note.path.clone(),
            )
        }),
        edit_word: if creature.is_none() {
            "Replace…"
        } else {
            "Edit"
        },
        // As `make_yours` acts: a creature the campaign owns opens in place, any other is copied.
        make_yours: creature.filter(|c| !c.party).map(|_| {
            let own = resolved
                .and_then(|id| snapshot.catalogue.entries.get(&id))
                .is_some_and(|indexed| indexed.private);
            if own {
                EDIT_OWN_CREATURE
            } else {
                MAKE_IT_YOURS
            }
        }),
        set_cr: creature
            .filter(|c| !c.party && !missing)
            .zip(definition)
            .filter(|(_, entry)| crate::difficulty::creature_xp(entry).is_none())
            .map(|_| {
                let own = resolved
                    .and_then(|id| snapshot.catalogue.entries.get(&id))
                    .filter(|indexed| indexed.private);
                match own {
                    Some(_) => "Its CR is not set. Set CR opens it here, at its CR.".to_owned(),
                    None => format!(
                        "{} gives no CR that Splat can read. Set CR opens a copy for this \
                         campaign at its CR. Save creature makes the copy and puts it in this row.",
                        resolved
                            .and_then(|id| snapshot.catalogue.entries.get(&id))
                            .map_or("Its file", |indexed| indexed.entry.path.as_str())
                    ),
                }
            }),
        first: i == 0,
        last: i + 1 == count,
        form,
    }
}

impl Encounters {
    /// The creature filter's choices: each fact's values among the creatures the open search
    /// offers, with how many have each. Asked only while the filter's menu is open, and made
    /// once for each read of the campaign and each search (all creatures, or a group's): a
    /// frame where neither changed shares the kept ones.
    pub fn filter_choices(
        &mut self,
        roster: Roster,
    ) -> Arc<splat::content::creature_filter::Choices> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Arc::default();
        };
        let unlinked = match roster {
            Roster::Encounter => self
                .draft
                .as_ref()
                .is_none_or(|draft| draft.add_to.is_some()),
            Roster::Group => true,
        };
        let list = snapshot.search_list(unlinked);
        let key = (list.revision, unlinked);
        match &self.filter_choices {
            Some((kept, choices)) if *kept == key => choices.clone(),
            _ => {
                #[cfg(any(test, feature = "test-support"))]
                FILTER_CHOICES_MADE.with(|made| made.set(made.get() + 1));
                let choices = Arc::new(splat::content::creature_filter::choices(
                    list.creatures().filter_map(|c| c.facets.as_ref()),
                ));
                self.filter_choices = Some((key, choices.clone()));
                choices
            }
        }
    }
}

/// Only groups available to any encounter can be copied into a starting roster. Build their
/// index once per campaign read and keep the result until the read or search changes.
#[derive(Default)]
pub(super) struct GroupFinder {
    query: Revised<String>,
    index: Memo<Revision, GroupIndex>,
    shown: Memo<(Revision, Revision), splat_content::matching::Shown>,
}

struct GroupIndex {
    groups: Arc<Vec<Arc<RunGroup>>>,
    names: splat_content::matching::NameList,
}

#[derive(Clone)]
pub struct GroupMatches {
    read: Revision,
    groups: Arc<Vec<Arc<RunGroup>>>,
    shown: splat_content::matching::Shown,
}

impl GroupMatches {
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    fn group(&self, at: usize) -> Option<&RunGroup> {
        self.groups.get(self.shown.at(at)?).map(Arc::as_ref)
    }

    pub fn preview(&self, at: usize) -> Option<&RunGroup> {
        self.group(at)
    }

    pub fn copy_blocked(&self, at: usize) -> Option<&'static str> {
        let group = self.group(at)?;
        (group.problem.is_some() || !group.warnings.is_empty())
            .then_some("Repair the group before copying it.")
    }

    pub fn row(&self, at: usize, page: &Encounters) -> Option<(String, String, Option<String>)> {
        let group = self.group(at)?;
        let mut detail = group.heading();
        if group.problem.is_none() {
            let snapshot = page.snapshot.as_ref()?;
            let mut setup = page.draft.as_ref()?.setup.clone();
            let first = setup.roster.len();
            setup.include_group(group, String::new);
            let after = roster_difficulty(
                &setup,
                &snapshot.catalogue,
                &snapshot.known_creature_names,
                &snapshot.scale,
                None,
            );
            detail.push_str(&format!(
                " · After Add: {}",
                Snapshot::starting_words(after)
            ));
            let mut warned = BTreeSet::new();
            for row in &setup.roster[first..] {
                let side = row.side_now().trim();
                let role = sides::encounter(&setup.sides, side);
                if role != group.sides.role(side) && warned.insert(side) {
                    let relation = if role == Role::Foe {
                        "hostile"
                    } else {
                        "neutral"
                    };
                    detail.push_str(&format!(
                        ". In this encounter, {} are {relation} to the party.",
                        design::reader::human_label(side)
                    ));
                }
            }
        }
        Some((group.name.clone(), detail, group.problem.clone()))
    }
}

impl Encounters {
    pub fn find_groups(&mut self, words: &str) -> Option<GroupMatches> {
        let read = self.plan_fights_revision();
        let snapshot = self.snapshot.as_ref()?;
        let finder = &mut self.group_finder;
        let index = finder.index.get_or(read, || {
            let groups: Vec<_> = snapshot.groups.for_any().cloned().collect();
            let names = splat_content::matching::NameList::new(
                groups.iter().map(|group| group.name.as_str()),
            );
            GroupIndex {
                groups: Arc::new(groups),
                names,
            }
        });
        finder.query.set(words.trim().to_lowercase());
        let shown = finder.shown.get_or((read, finder.query.revision()), || {
            index.names.holding(&finder.query)
        });
        Some(GroupMatches {
            read,
            groups: index.groups.clone(),
            shown: shown.clone(),
        })
    }

    /// Copy a complete group as a new draft. Never silently discard a broken member.
    pub fn copy_group_for_later(&mut self, matches: &GroupMatches, at: usize) {
        if matches.read == self.plan_fights_revision()
            && matches.copy_blocked(at).is_none()
            && let Some(group) = matches.group(at)
        {
            self.start_owned_group(Some(group));
        }
    }

    /// Copy the members that can join, as Arrivals does. Each member keeps its own changes and
    /// count. A party slot always brings one, so several allies need separate slots.
    pub fn add_saved_group(&mut self, matches: &GroupMatches, at: usize) {
        // The press belongs to the list the DM saw. An outside edit can replace it.
        if matches.read != self.plan_fights_revision() {
            return;
        }
        let Some(draft) = &mut self.draft else {
            return;
        };
        let Some(group) = matches.group(at).filter(|group| group.problem.is_none()) else {
            return;
        };
        draft.add_rows(super::Addition::Group(group.name.clone()), |draft| {
            draft.setup.include_group(group, actor_key);
        });
    }

    /// Unlike the general search, the Party tab also lists members already in the fight.
    pub fn party_choices(&self, words: &str) -> Vec<ResultRow> {
        let (Some(snapshot), Some(draft)) = (&self.snapshot, &self.draft) else {
            return Vec::new();
        };
        let query = words.trim().to_lowercase();
        snapshot
            .run_party()
            .iter()
            .filter(|c| c.lower.contains(&query))
            .filter_map(|c| snapshot.creature_by_id(c.entry.id))
            .map(|c| {
                ResultRow::of(
                    c,
                    draft.roster_position(c.id, &snapshot.catalogue).is_some(),
                )
            })
            .collect()
    }

    /// Act on the membership shown by the tab. A stale Add can never remove a row.
    pub fn set_party_member(&mut self, id: Uuid, include: bool) {
        let (Some(snapshot), Some(draft)) = (&self.snapshot, &mut self.draft) else {
            return;
        };
        let Some(member) = snapshot.creature_by_id(id).filter(|c| c.party) else {
            return;
        };
        let position = draft.roster_position(id, &snapshot.catalogue);
        match (include, position) {
            (true, None) => draft.add_rows(super::Addition::Named(member.name.clone()), |draft| {
                draft.add(id, true);
            }),
            (false, Some(at)) => {
                let key = draft.setup.roster[at].key.clone();
                self.roster_act(&key, RosterAct::Remove);
            }
            _ => {}
        }
    }
}
