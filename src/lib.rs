//! Desktop application and shared content APIs.
use crate::state_context::StateContext;
/// Typed messages (`design::outcome`). Public so that `sentence!` works and its compile-fail
/// proofs can name the types; screens use them through `design`.
#[doc(hidden)]
pub use design::outcome;
pub use splat_character::{character, memo};
pub use splat_execution::execution;

pub mod content {
    pub use splat_content::content::*;

    pub mod definitions {
        pub use splat_content::content::definitions::*;
        pub use splat_execution::execution::catalogue::{CatalogueReport, verify};
    }
}

extern crate self as splat;

// The GUI tests run many app instances at once. With glibc's malloc they used more memory and
// CPU.
#[cfg(all(test, not(target_env = "msvc")))]
#[global_allocator]
static TEST_ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

use splat_content_ui::art;
pub mod auth {
    pub use splat_content_ui::auth::{Session, connect};
}
use splat_campaign_packages::campaign_content;
use splat_content_ui::campaigns;
#[cfg(test)]
use splat_party::combat_sync;
mod commands;
#[cfg(test)]
mod content_integration_tests;
mod recovery;
use splat_content_ui::content_workspace;
use splat_content_ui::copy_dialog;
use splat_sessions_ui::credentials;
#[path = "design/app.rs"]
mod design;
#[cfg(test)]
mod fixtures;
mod gui;
// The layout parts are public only so that their `compile_fail` doc tests can name them.
/// The shared fact part (ruling M5), public only so that its doc tests can name it.
#[doc(hidden)]
pub use design::fact;
pub use design::layout;
/// The ownership and cost parts of `design` (kept results, the save row, per-change caches),
/// public only so that their compile-fail doc tests can name them. The app uses them through
/// `design`.
/// The DM screen's rule of a tile kind's kept state (`view_state!`), public only so that its
/// macro and its compile-fail doc tests can name it.
/// The DM screen's file, public only so that its compile-fail doc tests can name it.
#[doc(hidden)]
pub mod screen_file {
    pub use crate::screen::{DmScreen, FileName, ScreenFile};
}
#[doc(hidden)]
pub mod tile_state {
    pub use crate::gui::pages::screen::ViewState;
}
#[doc(hidden)]
pub mod ownership {
    pub use crate::design::components::ResultOrder;
    pub use crate::design::memo::{Changed, Key, Memo, Revised, Revision};
    pub use crate::design::results::{
        AtLimit, Cause, Change, DiskChanged, Ends, FailedAct, Fallback, File, Folder, Gone, Kept,
        Kind, Limit, Mismatch, Name, Owner, OwnerChanged, Part, Press, Projection, Recovery,
        Refusal, Results, Retained, Rows, RunRule, Shown, Step, Thing, Way,
    };
    pub use crate::design::save_row::{
        Diagnosis, DraftOrigin, DraftState, Primary, SaveWeight, SaveWord,
    };
}
use splat_content_ui::dndbeyond;
use splat_content_ui::hermetic;
use splat_content_ui::history;
use splat_content_ui::lookup;
use splat_content_ui::markdown_view;
use splat_content_ui::matching;
use splat_content_ui::persistence;
use splat_content_ui::requests;
use splat_content_ui::roll_table;
use splat_content_ui::rolls;
pub use splat_design::state_context;
use splat_encounters_ui::encounter_run;
#[cfg(test)]
use splat_encounters_ui::encounter_settings;
use splat_encounters_ui::encounter_settings::CombatFolder;
use splat_encounters_ui::encounters;
use splat_library_page::library;
use splat_party::party;
use splat_sessions_ui::processing;
#[cfg(test)]
use splat_sessions_ui::recording;
use splat_sessions_ui::sessions;
mod places;
mod rests;
mod screen;
mod settings;
#[cfg(test)]
use splat_content_ui::sheet_writer;
#[cfg(test)]
use splat_content_ui::test_support;
use splat_sessions_ui::timeline;
mod touchpad;
#[path = "trackers/app.rs"]
mod trackers;
mod ui_state;
mod world {
    pub use splat_content_ui::world::*;
    pub use splat_world_page::page;
}

use design::{Status, colors, icons};
pub use splat_design::{choice, create_reasons, lead, sentence, word};

/// Start Splat: a command when there are arguments, else the app's window.
pub fn run() {
    let Some(_instance) = start_process() else {
        return;
    };
    gui::run();
}

/// Run a command and exit when there are arguments; otherwise take this computer's instance lock.
/// `None` when another Splat holds it (the DM was told).
fn start_process() -> Option<Option<ui_state::InstanceLock>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        std::process::exit(commands::run(&args, &mut std::io::stdout().lock()));
    }
    let Some(dirs) = directories::ProjectDirs::from("", "", "splat") else {
        return Some(None);
    };
    match ui_state::InstanceLock::acquire(&dirs.config_dir().join("instance.lock")) {
        Ok(lock) => Some(Some(lock)),
        Err(error) => {
            rfd::MessageDialog::new()
                .set_title("Splat did not start")
                .set_description(error)
                .show();
            None
        }
    }
}

struct Splat {
    page: Page,
    /// The Campaign tab the DM chose last for each campaign, kept for the session
    /// (`campaign_tab`). A campaign not shown yet opens on Packages.
    campaign_tabs: std::collections::HashMap<uuid::Uuid, CampaignTab>,
    settings_tab: SettingsTab,
    encounter_section: EncounterSection,
    encounter_search_origin: Option<EncounterSection>,
    /// A chosen sheet takes priority over inventory when only one fits.
    party_sheet_open: bool,
    /// How far a touchpad scroll moves content. It belongs to this computer, not a campaign.
    touchpad_speed: touchpad::TouchpadSpeed,
    shown_page: Page,
    number_preview: Option<(Option<uuid::Uuid>, rolls::NumberPreview)>,
    /// Notes closed for Lookup, and they come back with it closed.
    notes_gave_way: bool,
    started: bool,
    close_state: CloseState,
    library: library::Library,
    campaign_content: campaign_content::CampaignContent,
    copy_dialog: Option<copy_dialog::CopyDialog>,
    settings: settings::Settings,
    campaigns: campaigns::Campaigns,
    dndbeyond: dndbeyond::DndBeyond,
    party: party::Party,
    sheet_names: places::SheetNames,
    roll_session: sessions::page::Played,
    party_page: splat_party_page::PartyPage,
    /// The party's rests taken in play: their ask, what is on its way to D&D Beyond, and the
    /// result.
    rests: rests::Rests,
    encounters: encounters::Encounters,
    lookup: lookup::Lookup,
    /// The house rules' trackers and the ledger; Lookup shows them, and the rail counts them.
    trackers: trackers::Trackers,
    sessions: sessions::page::Sessions,
    timeline: timeline::Book,
    timeline_page: timeline::page::TimelinePage,
    world_page: world::page::WorldPage,
    processing: processing::settings::ProcessingSettings,
    /// What the open run last told the timeline.
    run_fact: Option<timeline::RunFact>,
    /// Where Close fight goes: the page the run was opened from.
    run_origin: Page,
    /// What the party's carried state was last read for.
    carry_key: Option<(Option<uuid::Uuid>, design::memo::Revision, bool, Page, bool)>,
    /// New events and runs go to a session dated before today.
    old_session: bool,
    art: art::Loader,
    ui_store: ui_state::Store,
    recovery: recovery::Recovery,
    /// The active campaign's DM screen, as read from its file.
    screen: screen::DmScreen,
    /// What the UI state keeps for the DM screen: the row height and the grid shown.
    screen_kept: screen::Kept,
    /// The DM screen tile whose plan act this frame runs (`tiles::encounters`): a fight that
    /// does not start says why in that tile, in place of a move to Encounters.
    plan_asker: Option<screen::TabKey>,
}

impl Default for Splat {
    fn default() -> Self {
        Self {
            page: Page::default(),
            campaign_tabs: Default::default(),
            settings_tab: SettingsTab::default(),
            encounter_section: EncounterSection::default(),
            encounter_search_origin: None,
            party_sheet_open: false,
            touchpad_speed: touchpad::TouchpadSpeed::default(),
            shown_page: Page::default(),
            number_preview: None,
            notes_gave_way: false,
            started: false,
            close_state: CloseState::Open,
            library: Default::default(),
            campaign_content: Default::default(),
            copy_dialog: None,
            settings: Default::default(),
            campaigns: Default::default(),
            dndbeyond: Default::default(),
            party: Default::default(),
            sheet_names: Default::default(),
            roll_session: sessions::page::Played::No,
            party_page: Default::default(),
            rests: Default::default(),
            encounters: Default::default(),
            lookup: Default::default(),
            trackers: trackers::Trackers::with_ids(hermetic::new_uuid),
            sessions: Default::default(),
            timeline: Default::default(),
            timeline_page: Default::default(),
            world_page: Default::default(),
            processing: Default::default(),
            run_fact: None,
            run_origin: Page::Encounters,
            carry_key: None,
            old_session: false,
            art: Default::default(),
            ui_store: ui_state::Store::user(),
            recovery: Default::default(),
            screen: Default::default(),
            screen_kept: Default::default(),
            plan_asker: None,
        }
    }
}

/// The DM screen's fight tile when no fight is open.
pub(crate) const NO_FIGHT_OPEN: &str = "No fight open";

/// Run has its own keyboard and layout within the Encounters section.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Page {
    /// The DM screen: tiles on a grid, for play (`screen`).
    Screen,
    Run,
    #[default]
    Encounters,
    Sessions,
    Timeline,
    World,
    Party,
    Library,
    Campaign,
    Settings,
}

/// Only the wait for a package write can outlast a confirmed discard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseState {
    Open,
    Prompt,
    AfterApply { discard: bool },
}

/// Owner of one line of the close prompt. A page alone cannot distinguish a
/// Library draft from a Lookup draft beside the Library, or a scene from a note.
#[derive(Clone, Copy)]
enum CloseWork {
    AddCampaign,
    Library,
    Entry,
    Packages,
    Settings(SettingsForm),
    Session(sessions::page::CloseWork),
    WorldNpc,
    LookupNpc,
    Lookup(uuid::Uuid),
    World(uuid::Uuid),
    Page(Page),
    Run,
    Sync { loses: bool },
    Character,
    PartyInventory,
    PartyAction,
    PartySync,
    Recovery,
    Background,
}

type ReaderOwner = fn(uuid::Uuid) -> CloseWork;

/// The tab of a page that holds a draft.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DraftTab {
    Campaign(CampaignTab),
    Settings(SettingsTab),
}

/// A settings form, the one registration of its draft (`docs/design-system.md`, How settings
/// apply). Its save row (`kit::SaveRow`, built only for a form here), the rail's draft status,
/// the close guard, the close prompt's line and its Keep editing all read this one list, so a
/// form cannot be in one of them and missing from another, and each goes back to its own tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsForm {
    /// Campaign → Packages: the package selections, with Reload from disk.
    Packages,
    /// Campaign → Rules and runs.
    RunSettings,
    /// Campaign → Link and folder: the Session folder.
    SessionFolder,
    /// Campaign → Link and folder: one destination for combat files.
    CombatFolder(CombatFolder),
    /// The campaign details form (name and folder), on Settings → Account and Link and folder.
    CampaignDetails,
    /// Settings → Recording and processing.
    Recording,
}

impl SettingsForm {
    pub(crate) const ALL: [Self; 8] = [
        Self::Packages,
        Self::RunSettings,
        Self::SessionFolder,
        Self::CombatFolder(CombatFolder::Runs),
        Self::CombatFolder(CombatFolder::Encounters),
        Self::CombatFolder(CombatFolder::Groups),
        Self::CampaignDetails,
        Self::Recording,
    ];

    /// The ids of its save row's controls: `{id}-save`, `{id}-discard`, `{id}-cancel`.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Packages => "content",
            Self::RunSettings => "run-settings",
            Self::SessionFolder => "session-folder",
            Self::CombatFolder(CombatFolder::Runs) => "run-folder",
            Self::CombatFolder(CombatFolder::Encounters) => "encounter-folder",
            Self::CombatFolder(CombatFolder::Groups) => "group-folder",
            Self::CampaignDetails => "campaign-details",
            Self::Recording => "recording-settings",
        }
    }

    /// The rail's words while it holds a draft.
    pub(crate) fn draft_word(self) -> &'static str {
        match self {
            Self::Packages => CAMPAIGN_DRAFT,
            Self::RunSettings => encounters::RUN_SETTINGS_DRAFT,
            Self::SessionFolder => "Session folder draft",
            Self::CombatFolder(CombatFolder::Runs) => "Run folder draft",
            Self::CombatFolder(CombatFolder::Encounters) => "Encounter folder draft",
            Self::CombatFolder(CombatFolder::Groups) => "Group folder draft",
            Self::CampaignDetails => "Campaign details draft",
            Self::Recording => "Recording settings draft",
        }
    }

    /// The page and tab that hold it.
    pub(crate) fn place(self) -> (Page, DraftTab) {
        match self {
            Self::Packages => (Page::Campaign, DraftTab::Campaign(CampaignTab::Packages)),
            Self::RunSettings => (Page::Campaign, DraftTab::Campaign(CampaignTab::RunSettings)),
            Self::SessionFolder | Self::CombatFolder(_) => {
                (Page::Campaign, DraftTab::Campaign(CampaignTab::Link))
            }
            Self::CampaignDetails => (Page::Settings, DraftTab::Settings(SettingsTab::Account)),
            Self::Recording => (Page::Settings, DraftTab::Settings(SettingsTab::Recording)),
        }
    }

    /// The form holds changes that are not saved.
    pub(crate) fn unsaved(self, app: &Splat) -> bool {
        match self {
            Self::Packages => app.campaign_content.selections_changed(),
            Self::RunSettings => app.encounters.settings_unsaved(),
            Self::SessionFolder => app.sessions.folder_unsaved(),
            Self::CombatFolder(kind) => app.encounters.folder_unsaved(kind),
            Self::CampaignDetails => {
                app.campaigns.editing().is_some() && !app.campaigns.form_unchanged()
            }
            Self::Recording => app.processing.settings_unsaved(),
        }
    }

    /// The close prompt's line for its draft; `campaign` is the open campaign's name.
    fn close_line(self, campaign: &str) -> String {
        match self {
            Self::Packages => format!("Package selections for {campaign} have unsaved changes."),
            Self::RunSettings => format!("Run settings for {campaign} have unsaved changes."),
            Self::SessionFolder => {
                format!("The session folder for {campaign} has unsaved changes.")
            }
            Self::CombatFolder(kind) => format!(
                "The {} for {campaign} has unsaved changes.",
                kind.label().to_lowercase()
            ),
            Self::CampaignDetails => "Campaign details have unsaved changes.".to_owned(),
            Self::Recording => "Recording and processing settings have unsaved changes.".to_owned(),
        }
    }
}

/// The action belongs to the owner that supplied a rail line. Its displayed
/// words can change without redirecting a click to another draft.
#[derive(Clone, Copy)]
enum RailAction {
    Resume(CloseWork),
    Encounter,
    Creature,
    SyncStopped,
    SyncConflict(party::SheetOwner),
}

const LIBRARY_DRAFT: &str = "Library draft";
const WORLD_DRAFT: &str = "World draft";
const WORLD_REPAIR_DRAFT: &str = "World repair draft";
const CAMPAIGN_DRAFT: &str = "Package selections draft";

impl Page {
    fn name(self) -> &'static str {
        match self {
            Self::Screen => "DM screen",
            Self::Run => "Run",
            Self::Encounters => "Encounters",
            Self::Sessions => "Session",
            Self::Timeline => "Timeline",
            Self::World => "World",
            Self::Party => "Party",
            Self::Library => "Library",
            Self::Campaign => "Campaign",
            Self::Settings => "Settings",
        }
    }
    /// The page's line for a state it explains (its empty state, the no-campaign state): what
    /// the page is for (`purpose`), then `then`. The one way such a line is made, so no page
    /// leaves its purpose out (`gui::pages::page_empty`, the Library's no-campaign line in
    /// `gui::pages::library::header`).
    pub(crate) fn says(self, then: Option<&str>) -> String {
        match then {
            Some(then) => format!("{} {then}", self.purpose()),
            None => self.purpose().to_owned(),
        }
    }

    /// What the page is for, in one line: the start of its empty state and of the no-campaign
    /// state (`says`). The DM's first step there is the state's action. A new
    /// page does not compile until it has its line.
    pub(crate) fn purpose(self) -> &'static str {
        match self {
            Self::Screen => {
                "The DM screen keeps the party, the fight and your notes in view while you play."
            }
            Self::Run => "Run a fight turn by turn: whose turn it is, hit points and conditions.",
            Self::Encounters => {
                "Build fights from your party and the creatures this campaign can use, then run them at the table."
            }
            Self::Sessions => {
                "Plan each session and keep its notes, from tonight’s plan to what happened."
            }
            Self::Timeline => {
                "Keep what happened in the story in order: days, fights, rests and travel."
            }
            Self::World => "Keep notes on the people, places and things of your world.",
            Self::Party => "See your players’ characters, from D&D Beyond or made by hand.",
            Self::Library => {
                "Read and edit the rules, creatures, spells and items your campaigns use."
            }
            Self::Campaign => {
                "Choose what this campaign uses: its packages and rules, run settings, folder and D&D Beyond link."
            }
            Self::Settings => "Connect D&D Beyond, and add or choose your campaigns.",
        }
    }

    /// Whether the page works only in a campaign: with none open, the shell draws the
    /// no-campaign state in its place, and Ctrl+S saves nothing there.
    pub(crate) fn needs_campaign(self) -> bool {
        match self {
            Self::Screen
            | Self::Encounters
            | Self::Sessions
            | Self::Timeline
            | Self::World
            | Self::Party
            | Self::Campaign => true,
            // The run page sends the DM to Encounters with no campaign (`run::render`).
            Self::Run | Self::Library | Self::Settings => false,
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        // The page's name until it became the place for tonight.
        if name == "Sessions" {
            return Some(Self::Sessions);
        }
        [
            Self::Screen,
            Self::Encounters,
            Self::Sessions,
            Self::Timeline,
            Self::World,
            Self::Party,
            Self::Library,
            Self::Campaign,
            Self::Settings,
        ]
        .into_iter()
        .find(|page| page.name() == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum CampaignTab {
    #[default]
    Packages,
    RunSettings,
    Link,
}

impl CampaignTab {
    fn label(self) -> &'static str {
        match self {
            Self::Packages => "Packages",
            Self::RunSettings => "Rules and runs",
            Self::Link => "Link and folder",
        }
    }
}

/// A search and the chosen section share one measured list. In progress and unread files
/// scroll with it, so even a campaign with hundreds of paused fights stays virtual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum EncounterSection {
    #[default]
    Ready,
    Groups,
    History,
}

impl EncounterSection {
    fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready to run",
            Self::Groups => "Groups",
            Self::History => "History",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum SettingsTab {
    #[default]
    Account,
    Recording,
}

impl SettingsTab {
    fn label(self) -> &'static str {
        match self {
            Self::Account => "Campaigns and account",
            Self::Recording => "Recording and processing",
        }
    }
}

impl Splat {
    /// The window's own dialogs take the keyboard before the page or side panels.
    fn window_dialog_open(&self) -> bool {
        self.copy_dialog.is_some() || self.close_state != CloseState::Open
    }

    /// The Campaign page's tab for the open campaign: the one the DM chose last for it in this
    /// session, else Packages, where a campaign gets its content (a new one's first step is Add
    /// package) and where the header's content issues are repaired.
    fn campaign_tab(&self) -> CampaignTab {
        self.campaigns
            .active_id()
            .and_then(|id| self.campaign_tabs.get(&id).copied())
            .unwrap_or_default()
    }

    /// Show `tab` on the Campaign page, for the open campaign only: another campaign keeps its
    /// own tab.
    fn set_campaign_tab(&mut self, tab: CampaignTab) {
        if let Some(id) = self.campaigns.active_id() {
            self.campaign_tabs.insert(id, tab);
        }
    }

    /// Restore what this computer remembers (`ui_state`): the page, the session played, the
    /// open run, the touchpad speed. The app calls it once before its first frame.
    fn restore(&mut self) -> ui_state::UiState {
        self.started = true;
        let mut saved = self.ui_store.load();
        let active = self.campaigns.active_campaign();
        self.recovery.open(&self.ui_store, active.as_ref());
        self.touchpad_speed = saved.touchpad_speed;
        self.sessions.places = saved
            .session_places
            .get(ui_state::MAIN_WINDOW)
            .cloned()
            .unwrap_or_default();
        self.sessions.party_bar = saved.party_bar;
        self.party.sync_off.clone_from(&saved.party_sync_off);
        self.party.opened.clone_from(&saved.party_member);
        saved.restore_notebooks(active.as_ref().map(|campaign| campaign.id));
        self.sessions.notebooks.clone_from(&saved.notebooks);
        self.screen_kept = saved.dm_screen.clone();
        // With no page kept (a first launch), the app opens on Encounters, which with no
        // campaign is the no-campaign state and its Add campaign.
        self.page = saved
            .page
            .as_deref()
            .and_then(Page::from_name)
            .unwrap_or_default();
        if let (Some(open), Some(active)) = (&saved.open_run, &active)
            && open.campaign == active.id
        {
            self.encounters.restore_run(&open.path, active);
            if let Some(run) = self.encounters.run() {
                self.sessions.restore_run(run.id(), open.owner);
            }
        }
        saved
    }

    /// What this computer remembers now, with the UI's column widths.
    fn ui_state_now(
        &self,
        column_widths: std::collections::BTreeMap<String, f32>,
    ) -> ui_state::UiState {
        let active = self.campaigns.active_campaign();
        ui_state::UiState {
            column_widths,
            touchpad_speed: self.touchpad_speed,
            party_bar: self.sessions.party_bar,
            party_sync_off: self.party.sync_off.clone(),
            party_member: self.party.opened.clone(),
            old_session_list_open: false,
            notebooks: self.sessions.notebooks.clone(),
            dm_screen: self.screen_kept.clone(),
            // Each window's place is its root's (`SplatRoot::follow_window`).
            windows: Default::default(),
            // With a run open, the page it began on: Close fight goes back there after a restart.
            page: Some(
                if self.page == Page::Run {
                    self.run_origin
                } else {
                    self.page
                }
                .name()
                .to_owned(),
            ),
            session_places: self.ui_store.with_places(&self.sessions.places),
            old_playing: None,
            open_run: self.encounters.run().and_then(|run| {
                Some(ui_state::OpenRun {
                    campaign: active.as_ref()?.id,
                    path: run.path()?.to_path_buf(),
                    owner: Some((run.id(), self.sessions.run_destination())),
                })
            }),
        }
    }

    fn road_fight(&mut self, fact: &timeline::RunFact) -> sessions::page::RoadFight {
        sessions::page::RoadFight {
            source: self.encounters.run().and_then(encounter_run::Run::source),
            name: fact.name.clone(),
            targets: self.encounters.plan_kept().names,
            runs: self.encounters.saved_runs(),
        }
    }

    /// F9, W5-D1: a fight that enters the Timeline now, from a plan line that a journey's check
    /// wrote, is played at that check (`Sessions::road_at_begin`). Else it goes after the
    /// session's last event as any fight does, and the run's notice line says why.
    fn road_of_entering_fight(
        &mut self,
        fact: &timeline::RunFact,
    ) -> Option<(timeline::checks::RoadMark, timeline::Within)> {
        let entering = fact.state == timeline::RunState::Running
            && !self.timeline.events().iter().any(|event| {
                event.run == Some(fact.id)
                    || (fact.copied_from.is_some() && event.run == fact.copied_from)
            });
        if !entering {
            return None;
        }
        let session = self.sessions.current();
        let fight = self.road_fight(fact);
        self.sessions
            .road_at_begin(&self.timeline, session, &fight)?
            .inspect_err(|why| self.tell_run(why.words()))
            .ok()
    }

    /// The fight just placed is saved and checked again after the merge
    /// (`Sessions::confirm_road`).
    fn confirm_road(&mut self, fact: &timeline::RunFact, mark: &timeline::checks::RoadMark) {
        let session = self.sessions.current();
        let fight = self.road_fight(fact);
        if let Some(why) =
            self.sessions
                .confirm_road(&mut self.timeline, session, fact.id, &fight, mark)
        {
            self.tell_run(why.words());
        }
    }

    fn tell_run(&mut self, words: &str) {
        if let Some(run) = self.encounters.run_mut() {
            run.tell(words.to_owned());
        }
    }

    /// Where the party stands in the session being played, from the timeline and the last
    /// fight's file. It is read again when any of those could have changed.
    fn update_carry(&mut self) {
        let session = self.sessions.current();
        let active = self.campaigns.active_campaign();
        let directory = active
            .as_ref()
            .and_then(|campaign| self.encounters.run_directory(campaign));
        // The folder comes with a background read, so a restart gets here before it does. The
        // key holds the Timeline's revision, so an unchanged frame walks no event. A word edit
        // that changed nothing the carry reads (`CarryInput`: not a fight's notes, nor any
        // event's place) reads nothing again (`Book::word_edits_since`).
        let key = (
            session,
            self.timeline.revision(),
            self.run_fact.is_some(),
            self.page,
            directory.is_some(),
        );
        let only_words = self.carry_key.as_ref().is_some_and(|kept| {
            (&kept.0, &kept.2, &kept.3, &kept.4) == (&key.0, &key.2, &key.3, &key.4)
                && self
                    .timeline
                    .word_edits_since(kept.1)
                    .is_some_and(|edits| edits.iter().all(|edit| !edit.carry))
        });
        if only_words {
            self.carry_key = Some(key);
            return;
        }
        if self.carry_key.as_ref() == Some(&key) {
            return;
        }
        let switched = self
            .carry_key
            .as_ref()
            .is_some_and(|last| last.0 != session)
            && (session.is_some() || self.sessions.live_place().is_none());
        self.carry_key = Some(key);
        if session.is_some() {
            // One walk of the events (`party_state`), counted: a test sees that a word edit
            // reads nothing again.
            timeline::walked(self.timeline.events().len());
        }
        let state = timeline::party_state(self.timeline.events(), session);
        let carry = active
            .filter(|_| state.rested || !state.fights.is_empty())
            .map(|campaign| {
                let mut carry = encounter_run::Carry {
                    rest_order: state.rest_order,
                    from: "the long rest".to_owned(),
                    full: state.rested,
                    values: Default::default(),
                    missing: Vec::new(),
                };
                // The fight that gave each member's value.
                let mut from = std::collections::BTreeMap::new();
                for (run, name) in state.fights {
                    let read = directory
                        .as_ref()
                        .ok_or_else(String::new)
                        .and_then(|directory| encounter_run::find_run(directory, campaign.id, run))
                        .and_then(|path| encounter_run::party_at_end(&path, campaign.id));
                    match read {
                        // A later fight has the newer word on anyone who was in it.
                        Ok(values) => {
                            from.extend(values.keys().map(|id| (*id, (run, name.clone()))));
                            carry.values.extend(values);
                        }
                        Err(_) => carry.missing.push(name),
                    }
                }
                // A long rest a sheet took from Party or the DM screen replaces its fight value.
                self.party.drop_rested(&mut carry, from);
                carry
            });
        self.party.tonight.revise(|tonight| {
            tonight.clone_from(&carry);
            design::memo::Changed::Yes
        });
        if let Some(run) = self.encounters.run_mut() {
            if switched {
                run.switch_setup_session(carry.as_ref());
            }
            if let Some(carry) = &carry {
                run.remember_rest(carry.rest_order);
            }
        }
        self.encounters.carry = carry;
    }

    /// The page the rail marks.
    fn visible_page(&self) -> Option<Page> {
        Some(self.page)
    }

    fn blocked_switch(&self) -> Option<&'static str> {
        if self.recovery.would_lose_campaign() {
            return Some("Save your drafts before changing campaigns.");
        }
        self.campaign_lock(true)
    }

    /// The combat folder and rules drafts belong to this campaign. A switch would lose them,
    /// but an edit in the same folder leaves them in place over the new manifest.
    fn blocked_campaign_edit(&self) -> Option<&'static str> {
        self.campaign_lock(false)
    }

    /// An unsent form, its name in the rail and its switcher's reason. The rail
    /// links to every owner even while a different one blocks the switch.
    fn pending_forms(&self) -> impl Iterator<Item = (CloseWork, &'static str, &'static str)> {
        use sessions::page::CloseWork as Session;
        self.sessions
            .campaign_forms()
            .map(|form| {
                let (word, reason) = match form {
                    Session::Form => (
                        "Session draft",
                        "Finish the session details before changing campaigns.",
                    ),
                    Session::NewTemplate => (
                        "Template draft",
                        "Finish the new template before changing campaigns.",
                    ),
                    Session::Scene => (
                        "Scene draft",
                        "Finish the new scene before changing campaigns.",
                    ),
                    Session::Note | Session::Template => {
                        unreachable!("only forms block the switch")
                    }
                };
                (CloseWork::Session(form), word, reason)
            })
            .chain(
                [
                    self.party.by_hand.dirty().then_some((
                        CloseWork::Character,
                        "Character draft",
                        "Save or discard the character before changing campaigns.",
                    )),
                    self.library.package_draft().then_some((
                        CloseWork::Packages,
                        "Package draft",
                        "Finish the package form before changing campaigns.",
                    )),
                    self.library.entry_draft().then_some((
                        CloseWork::Entry,
                        "Entry draft",
                        "Finish the new entry before changing campaigns.",
                    )),
                ]
                .into_iter()
                .flatten(),
            )
    }

    fn campaign_lock(&self, switching: bool) -> Option<&'static str> {
        if self.encounters.has_run() {
            Some("Close the fight to change campaigns.")
        } else if self.sessions.recording() {
            Some("Stop the recording to change campaigns.")
        } else if self.sessions.processing() {
            Some("Wait for processing to finish, or cancel it, to change campaigns.")
        } else if self.campaign_content.applying() {
            Some("Wait until Apply has finished.")
        } else if self.party.unconfirmed() && self.recovery.campaign.is_none() {
            Some(
                "Review your sheet changes in Party before changing campaigns. Splat cannot keep a local copy.",
            )
        } else if self.party.reader.inventory.writing() {
            Some("Wait for D&D Beyond to confirm the inventory change before changing campaigns.")
        } else if self.party.sheet_actions().next().is_some() {
            Some("Wait for D&D Beyond to confirm the sheet action before changing campaigns.")
        } else if self.rests.waiting() {
            // Its answer holds a sheet of this campaign's party, for this campaign's folder.
            Some("Wait for D&D Beyond to answer the rest to change campaigns.")
        } else if self.sessions.busy_with_edit() {
            Some("Resolve the unsaved session file to change campaigns.")
        } else if self.timeline.not_saved() {
            Some("Resolve the unsaved Timeline file to change campaigns.")
        } else if let Some((_, _, reason)) = self
            .pending_forms()
            .find(|(owner, ..)| switching || !matches!(owner, CloseWork::Session(_)))
        {
            Some(reason)
        } else if self.world_page.dirty()
            || self.world_page.has_generated()
            || self.lookup.generated_name().is_some()
            || self.any_unsaved_edits()
            || self.campaign_content.dirty()
            || self.library.dirty()
            || if switching {
                self.encounters.dirty() || self.sessions.holds_campaign() || self.timeline.unsaved()
            } else {
                self.encounters.draft_dirty()
            }
        {
            Some("Save or discard your changes to change campaigns.")
        } else {
            None
        }
    }

    /// A World entry form with changes, in World or Lookup.
    fn any_unsaved_edits(&self) -> bool {
        self.world_page.reader.has_unsaved_edits() || self.lookup.reader.has_unsaved_edits()
    }

    /// Everything closing the app would lose, by name, with the page (and tab) where it can be
    /// kept.
    fn unsaved_items(&self) -> Vec<(String, CloseWork)> {
        let campaign = self
            .campaigns
            .active_campaign()
            .map_or_else(|| "this campaign".to_owned(), |c| c.name);
        let mut items = Vec::new();
        if let Some((name, owner)) = self.library.draft_place() {
            items.push((
                format!("\u{201c}{name}\u{201d} in {owner} has unsaved changes."),
                CloseWork::Library,
            ));
        }
        for form in SettingsForm::ALL {
            if form.unsaved(self) {
                items.push((form.close_line(&campaign), CloseWork::Settings(form)));
            }
        }
        if let Some(path) = self.campaign_content.dirty_repairs().next() {
            items.push((
                format!("The repair of {path} has unsaved changes."),
                CloseWork::Page(Page::Campaign),
            ));
        }
        if self.world_page.dirty() {
            items.push((
                "A World note repair has unsaved changes.".into(),
                CloseWork::Page(Page::World),
            ));
        }
        if let Some(name) = self.world_page.held_npc() {
            items.push((
                format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                CloseWork::WorldNpc,
            ));
        }
        // An NPC that Lookup rolled and holds; Lookup opens beside any page.
        if let Some(name) = self.lookup.generated_name() {
            items.push((
                format!("The generated NPC \u{201c}{name}\u{201d} is not saved."),
                CloseWork::LookupNpc,
            ));
        }
        for (name, owner) in self.world_edits() {
            items.push((
                format!("Edits to \u{201c}{name}\u{201d} are not saved."),
                owner,
            ));
        }
        let name = self.encounters.draft_name().unwrap_or_default();
        if self.encounters.encounter_dirty() {
            items.push((
                format!(
                    "{} \u{201c}{name}\u{201d} has unsaved changes.",
                    self.encounters.draft_kind()
                ),
                CloseWork::Page(Page::Encounters),
            ));
        }
        if self.encounters.creature_dirty() {
            items.push((
                format!("A creature in \u{201c}{name}\u{201d} has unsaved changes."),
                CloseWork::Page(Page::Encounters),
            ));
        }
        if let Some(run) = self.encounters.run().filter(|run| run.pending_sync()) {
            let loss = run.sync_loss();
            let loses = loss.is_some();
            let saved = run.sync_names(|sync| sync.unconfirmed() && !sync.unsent_only_here());
            let mut words = loss.unwrap_or_default();
            if !saved.is_empty() {
                if loses {
                    words.push(' ');
                }
                words.push_str(&format!(
                    "D&D Beyond has not confirmed changes to {}.",
                    saved.join(", ")
                ));
            }
            let actions = run.sync_names(|sync| sync.awaiting_action());
            if !actions.is_empty() {
                if !words.is_empty() {
                    words.push(' ');
                }
                words.push_str(&format!(
                    "D&D Beyond has not confirmed the sheet action for {}. If you close now, check the sheet before trying again.",
                    actions.join(", ")
                ));
            }
            items.push((words, CloseWork::Sync { loses }));
        }
        if self.party.by_hand.dirty() {
            items.push((
                "A character on the Party page has unsaved changes.".to_owned(),
                CloseWork::Character,
            ));
        }
        if self.party.reader.inventory.writing() {
            items.push(("D&D Beyond has not confirmed the party inventory change. If you close now, check the inventory before trying again.".to_owned(), CloseWork::PartyInventory));
        }
        for name in self.party.sheet_actions() {
            items.push((
                format!("D&D Beyond has not confirmed the sheet action for {name}. If you close now, check the sheet before trying again."),
                CloseWork::PartyAction,
            ));
        }
        for sheet in self.party.pending_sheets() {
            items.push((
                format!(
                    "{} · {}. {}",
                    sheet.name,
                    sheet.values.join(" · "),
                    sheet.advice
                ),
                CloseWork::PartySync,
            ));
        }
        if let Some(name) = self.encounters.run_not_saved() {
            items.push((
                format!("Run \u{201c}{name}\u{201d} could not be saved."),
                CloseWork::Run,
            ));
        }
        for (line, work) in self.sessions.close_items() {
            items.push((line, CloseWork::Session(work)));
        }
        if self.timeline.not_saved() {
            items.push((
                "The timeline is not saved.".to_owned(),
                CloseWork::Page(Page::Timeline),
            ));
        }
        if self.sessions.recording() {
            items.push((
                "Closing stops the recording. What is recorded so far is kept.".to_owned(),
                CloseWork::Background,
            ));
        }
        if self.sessions.processing() {
            items.push((
                "Closing stops processing. What is done is kept. Continue processing goes on from there.".to_owned(),
                CloseWork::Background,
            ));
        }
        self.check_recovery(&mut items);
        // A recovered Recording form never includes a key or keyring operation.
        if let Some(words) = self.processing.key_close_warning() {
            items.push((words, CloseWork::Settings(SettingsForm::Recording)));
        }
        items
    }

    fn can_save_on_close(&self, items: &[(String, CloseWork)]) -> bool {
        !items.is_empty()
            && items.iter().all(|(_, work)| match work {
                CloseWork::Library => self.library.can_save_and_close(),
                CloseWork::Session(item) => self.sessions.can_save_on_close(*item),
                _ => false,
            })
    }

    /// Check again at the press. A failed write leaves the window open and the
    /// prompt reads the remaining work on its next draw.
    fn save_for_close(&mut self) -> bool {
        let items = self.unsaved_items();
        if !self.can_save_on_close(&items) {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Library))
            && !self.library.save_for_close()
        {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Session(_)))
            && !self.sessions.save_for_close(items.iter().any(|(_, work)| {
                matches!(work, CloseWork::Session(sessions::page::CloseWork::Form))
            }))
        {
            return false;
        }
        true
    }

    /// Go to `page`, on `tab` when it has one: where a draft is kept.
    pub(crate) fn go_to(&mut self, page: Page, tab: Option<DraftTab>) {
        self.page = page;
        match tab {
            Some(DraftTab::Campaign(tab)) => self.set_campaign_tab(tab),
            Some(DraftTab::Settings(tab)) => self.settings_tab = tab,
            None => {}
        }
    }

    /// The two readers of World notes, with the way back to each one's edit.
    fn world_readers(&self) -> [(&crate::world::Reader, ReaderOwner); 2] {
        [
            (&self.world_page.reader, CloseWork::World),
            (&self.lookup.reader, CloseWork::Lookup),
        ]
    }

    /// Resolve names only for an explicit request, never to paint a closed rail link.
    fn world_edits(&self) -> Vec<(String, CloseWork)> {
        let mut edits = Vec::new();
        for (reader, owner) in self.world_readers() {
            // A field and the prose can remember different names after a rename.
            // A reader has only one destination for the two edits.
            let mut seen = std::collections::HashSet::new();
            for (id, name) in reader.unsaved_edits() {
                if seen.insert(id) {
                    edits.push((name, owner(id)));
                }
            }
        }
        edits
    }

    /// Whether World note `id` has work that is not saved, in either reader: the one answer
    /// for its list row's mark and the reader's title (`world::Reader::unsaved`); the leave
    /// question (`unsaved_items`) names the same sources.
    pub(crate) fn world_note_unsaved(&self, id: uuid::Uuid) -> bool {
        self.world_readers()
            .into_iter()
            .any(|(reader, _)| reader.unsaved(id))
    }

    /// What the World page, Lookup and the roll tables in them need from the rest of the app.
    fn follow_world(&mut self, ctx: &StateContext) {
        let sides = self.encounters.run().map(|run| run.side_names());
        let in_run = self
            .encounters
            .run()
            .map(|run| run.arrivals_in_run())
            .unwrap_or_default();
        if let Some(words) = self.world_page.ask_lookup.take() {
            self.notes_give_way();
            self.lookup.search_for(&words);
        }
        if let Some(path) = self.lookup.open_world_repair.take()
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            self.world_page.open_repair(&campaign, &path);
            self.lookup.close();
            self.page = Page::World;
        }
        if let Some(card) = self.lookup.open_world_names.take() {
            // An unsaved NPC on the World page is never replaced. Lookup keeps its own, and the
            // World page's card shows the same help.
            if self.world_page.has_generated() {
                self.lookup.keep_generated(card);
                self.world_page.lookup_kept();
            } else {
                self.world_page.show_generated(card);
            }
            self.lookup.close();
            self.page = Page::World;
        }
        if self.world_page.wants_lookup_npc() {
            self.world_page
                .set_lookup_npc(self.lookup.generated_name().map(str::to_owned));
        }
        if let Some(id) = ctx.take(requests::REVEAL_ENCOUNTER_NPC)
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            self.world_page.reveal(campaign.id, id);
            self.page = Page::World;
        }
        if let Some(id) = self.library.open_world_npc.take()
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            self.world_page.reveal(campaign.id, id);
            self.lookup.refresh();
            self.page = Page::World;
        }
        // The Library's `Open in World` and `Open in Encounters`.
        if let Some(open) = self.library.open_elsewhere.take()
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            match open {
                library::model::OpenElsewhere::World(id) => {
                    self.world_page.reveal(campaign.id, id);
                    self.page = Page::World;
                }
                library::model::OpenElsewhere::Encounter(id) => {
                    match self.encounters.edit_from_plan(id, None, &campaign) {
                        Ok(()) => self.page = Page::Encounters,
                        Err(reason) => self.library.report_error(reason),
                    }
                }
            }
        }
        let mut refresh = std::mem::take(&mut self.world_page.reload);
        // World texts: the timer's saves, a shown text's look at its file, and the index's
        // read of the notes the DM has left (`world::texts::Texts::poll`).
        let texts = self.world_page.reader.texts().clone();
        refresh.add(texts.poll(std::time::Instant::now()));
        if texts.timer_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let played = self.sessions.current_link();
        self.sessions
            .relink_log_sessions([&mut self.world_page.reader, &mut self.lookup.reader]);
        let day = timeline::day_now(self.timeline.events());
        let start_blocked = self.encounters.plan_blocked();
        // A Log line whose entry is gone waits for no one; the footer says its words.
        if let Some(index) = self.lookup.index() {
            self.world_page.reader.forget_gone_log_lines(&index);
            self.lookup.reader.forget_gone_log_lines(&index);
        }
        // The app's one store of world texts (`world::texts`): both readers, Encounters and the
        // Library write through it.
        self.lookup.reader.use_texts_of(&self.world_page.reader);
        let store = self.world_page.reader.texts();
        if !self
            .encounters
            .world_texts
            .as_ref()
            .is_some_and(|kept| kept.same(store))
        {
            self.encounters.world_texts = Some(store.clone());
        }
        if !self
            .library
            .world_texts
            .as_ref()
            .is_some_and(|kept| kept.same(store))
        {
            self.library.world_texts = Some(store.clone());
        }
        // An edit form in one reader holds back the other's Log field for that entry, and the
        // one save row on screen says so (ruling Q-t).
        self.lookup.reader.share_with(&mut self.world_page.reader);
        self.world_page.reader.share_with(&mut self.lookup.reader);
        let mut start_fight = None;
        // A reader's `Add to fight` (round 27 FJ5), with the reader that asked, for its reason.
        let mut add_to_fight = None;
        // The campaign and run that own a refusal of `Add to fight`.
        let run_owner = self
            .encounters
            .run()
            .map(|run| run.id())
            .and_then(|run| Some((self.campaigns.active_campaign()?.id, run)));
        // Beside the encounter editor, Lookup's reader offers no Start fight: the editor's own
        // primary Start fight is the one there.
        self.lookup.reader.beside_editor =
            self.page == Page::Encounters && self.encounters.editor_open();
        for (at, reader) in [&mut self.world_page.reader, &mut self.lookup.reader]
            .into_iter()
            .enumerate()
        {
            reader.start_blocked = start_blocked;
            if let Some(fight) = reader.start_fight.take() {
                start_fight = Some(fight);
            }
            if let Some(fight) = reader.add_to_fight.take() {
                add_to_fight = Some((at, fight));
            }
            reader.played.clone_from(&played);
            reader.day = day;
            reader.sides = sides.clone();
            reader.run_owner = run_owner;
            reader.in_run = in_run.clone();
            if let Some(index) = reader.select_run.take()
                && let Some(run) = self.encounters.run_mut()
            {
                run.select_arrival(index);
                self.page = Page::Run;
            }
            if let Some(id) = reader.open_timeline.take() {
                self.timeline_page.reveal(&id, &self.timeline);
                self.page = Page::Timeline;
            }
            if let Some(join) = reader.join.take()
                && let Some(run) = self.encounters.run_mut()
            {
                run.add_group(join.group, join.total);
                self.page = Page::Run;
                if join.saved {
                    refresh.add(lookup::Changed::Everything);
                }
            }
        }
        self.lookup.files_written(refresh);
        if let Some(fight) = start_fight {
            self.start_fight_with(&fight);
        }
        // The run's own add: one creature joins, and the run header's Undo takes it away. A
        // refusal waits in the asking reader's footer, owned by this campaign and run; a join
        // ends the entry's refusal in both readers.
        // An NPC joins under their own name with their stat block (round 28 FJ7).
        if let Some((at, add)) = add_to_fight
            && let Some(index) = self.lookup.index()
            && let Some(reason) = self.add_from_reader(&index, &add)
        {
            let reader = if at == 0 {
                &mut self.world_page.reader
            } else {
                &mut self.lookup.reader
            };
            reader.refuse(add.entry, reason);
        }
        if let Some(roll) = roll_table::take_roll(ctx) {
            let result = match self.encounters.run_mut() {
                Some(run) if !run.ended() => run.roll_table(roll),
                _ => roll_table::roll_alone(&roll),
            };
            roll_table::settle_roll(ctx, result.unwrap_or_else(|error| error));
        }
    }

    /// Add from Library, Lookup or World. Only the asking reader reports a
    /// refusal. A successful add ends that entry's refusal in every reader.
    fn add_from_reader(
        &mut self,
        index: &lookup::ContentIndex,
        add: &world::AddToFight,
    ) -> Option<String> {
        let stat_block = &index.items[index.position(add.stat_block)?].entry;
        let npc = add
            .npc
            .then(|| index.position(add.entry))
            .flatten()
            .map(|position| &index.items[position].entry);
        let run = self.encounters.run_mut()?;
        if let Err(reason) = run.add_entry_to_fight(std::sync::Arc::new(stat_block.clone()), npc) {
            return Some(reason);
        }
        self.world_page.reader.added_to_fight(add.entry);
        self.lookup.reader.added_to_fight(add.entry);
        None
    }

    /// Make a note and put it in play. Keep the page that asked for it.
    /// A failed write opens Rules and runs to show the reason and repair options.
    fn make_house_rule_note(&mut self) {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return;
        };
        match self.encounters.make_house_rule_note(&campaign) {
            Ok(_) => {
                self.lookup.refresh();
                self.lookup.files_changed = true;
            }
            Err(error) => {
                self.encounters.say_settings_error(error);
                self.page = Page::Campaign;
                self.set_campaign_tab(CampaignTab::RunSettings);
            }
        }
    }

    /// A fight that nobody planned, from a reader's `Start fight`: it starts, or Encounters says
    /// why it cannot, as a planned fight's `Start fight` does.
    fn start_fight_with(&mut self, fight: &world::StartFight) {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return;
        };
        self.encounters
            .start_fight_with(fight, &campaign, self.campaigns.modules());
        if !self.encounters.go_to_run {
            self.page = Page::Encounters;
        }
    }

    /// A press in Trackers, applied after Lookup drew. The act reads the day count at the click:
    /// the Timeline reads its file again if it changed, and Trackers follows it.
    fn apply_tracker_act(&mut self) {
        if self.trackers.pressed() {
            // When the file changed or cannot be read under an edit that waits for its pause,
            // the Timeline says so, and the day count is not known: no day act records.
            self.timeline.read_if_changed();
            self.trackers.follow_clock(trackers::clock(&self.timeline));
            self.trackers.apply_pressed();
        }
    }

    /// `Add to Timeline` after a tracker act: a second act, a Major event with the act's label
    /// and its line in the session being played, with the Timeline's own `Undo add`.
    fn add_tracker_act_to_timeline(&mut self) {
        if let Some((entry, title)) = self.trackers.wants_timeline.take() {
            let event = self
                .timeline
                .add(timeline::Kind::Event, self.trackers.played);
            if let Some(added) = self.timeline.event_mut(&event) {
                added.title = title.clone();
            }
            // One Undo, owned by the event: the Timeline keeps it, and Trackers holds its ticket.
            self.trackers.added =
                self.timeline
                    .record_added(&event)
                    .map(|ticket| trackers::Added {
                        entry,
                        event,
                        title,
                        not_saved: None,
                        ticket,
                        refused: None,
                        seen: None,
                    });
        }
        if let Some(event) = self.trackers.wants_undo_add.take()
            && let Some(added) = &self.trackers.added
            && added.event == event
        {
            self.timeline.undo_added(&added.ticket);
        }
        // Read the Timeline's result again only when its events' acts changed.
        let revision = self.timeline.acts_revision();
        if let Some(added) = &mut self.trackers.added
            && added.seen != Some(revision)
        {
            added.seen = Some(revision);
            match self.timeline.added_by(&added.ticket) {
                Some(refused) => added.refused = refused,
                None => self.trackers.added = None,
            }
        }
        if let Some(added) = &mut self.trackers.added {
            added.not_saved = self.timeline.event_not_saved(&added.event);
        }
    }

    /// One panel beside the page at a time.
    fn toggle_lookup(&mut self) {
        self.notes_give_way();
        self.lookup.toggle();
    }

    /// Open the entry `id` in Lookup, beside the page (a row's Ctrl+click or middle click).
    pub(crate) fn open_in_lookup(&mut self, id: uuid::Uuid) {
        self.notes_give_way();
        self.lookup.open_id(id);
    }

    /// A campaign sync copy can have a different id in Lookup. Resolve the file again
    /// at the press, including the owner when two packages use the same relative path.
    pub(crate) fn open_library_file(&mut self, file: &lookup::EntryFile) {
        let position = self
            .lookup
            .index()
            .ok_or_else(|| format!("Wait for Lookup to load before opening {}.", file.path))
            .and_then(|index| index.at_entry_file(file));
        match position {
            Ok(at) => {
                self.notes_give_way();
                self.lookup.open_position(at);
            }
            Err(reason) => self.library.report_error(reason),
        }
    }

    fn notes_give_way(&mut self) {
        self.notes_gave_way |= self.sessions.notes_open;
        self.sessions.notes_open = false;
    }

    fn toggle_notes(&mut self) {
        self.notes_gave_way = false;
        if self.page != Page::Sessions {
            self.lookup.close();
        }
        self.sessions.toggle_notes(self.page == Page::Sessions);
    }

    /// What is unsure, always where the DM looks (principle 6).
    fn statuses(&self) -> Vec<(Status<'static>, Option<RailAction>)> {
        use RailAction::{Encounter, Resume, SyncConflict, SyncStopped};

        let c = colors();
        let mut statuses = Vec::new();
        let mut draft = |word, action| {
            statuses.push((
                Status {
                    icon: icons::DRAFT,
                    word,
                    color: c.document.unsaved,
                },
                Some(action),
            ))
        };
        if self.library.dirty() {
            draft(LIBRARY_DRAFT, Resume(CloseWork::Library));
        }
        if self.campaign_content.dirty_repairs().next().is_some() {
            draft("Repair drafts", Resume(CloseWork::Page(Page::Campaign)));
        }
        if self.world_page.dirty() {
            draft(WORLD_REPAIR_DRAFT, Resume(CloseWork::Page(Page::World)));
        }
        if self.world_page.has_generated() {
            draft(world::page::UNSAVED_NPC, Resume(CloseWork::WorldNpc));
        }
        if self.lookup.generated_name().is_some() {
            draft(world::page::UNSAVED_NPC, Resume(CloseWork::LookupNpc));
        }
        if self.encounters.encounter_dirty() {
            draft(self.encounters.draft_word(), Encounter);
        }
        if self.encounters.creature_dirty() {
            draft(encounters::CREATURE_DRAFT, RailAction::Creature);
        }
        for form in SettingsForm::ALL {
            if form.unsaved(self) {
                draft(form.draft_word(), Resume(CloseWork::Settings(form)));
            }
        }
        if self.sessions.folder_missing() {
            statuses.push((
                Status {
                    icon: icons::WARN,
                    word: "Session folder not found",
                    color: c.result.warning,
                },
                Some(Resume(CloseWork::Page(Page::Sessions))),
            ));
        }
        if self.timeline.unreadable().is_some() {
            statuses.push((
                Status {
                    icon: icons::ERROR,
                    word: "Timeline not readable",
                    color: c.document.invalid,
                },
                Some(Resume(CloseWork::Page(Page::Timeline))),
            ));
        }
        let filing = self
            .run_fact
            .as_ref()
            .is_some_and(|fact| !matches!(fact.state, timeline::RunState::Ended(_)));
        if filing && self.old_session {
            statuses.push((
                sessions::page::NotTonight::rail(),
                Some(Resume(CloseWork::Page(Page::Sessions))),
            ));
        }
        if self.party.sync_stopped {
            statuses.push((party::SyncStopped::rail(), Some(SyncStopped)));
        }
        if let Some(owner) = self.party.conflicted_sheet() {
            statuses.push((
                Status {
                    icon: icons::WARN,
                    word: if self.party.unconfirmed() {
                        splat_party::combat_sync::UNSENT_SHEET_CHANGES
                    } else {
                        "Combat sync conflict"
                    },
                    color: c.sync.conflict,
                },
                Some(SyncConflict(owner)),
            ));
        }
        statuses
    }

    /// Before the Run page draws: the app's facts that the run shows. `room` is
    /// the page's width and `window` the window's content width. False when there is no run.
    pub(crate) fn run_page_begin(&mut self, room: f32, window: f32) -> bool {
        if !self.encounters.has_run() {
            return false;
        }
        let planned = self
            .sessions
            .tonight_groups(self.encounters.plan_fights_revision(), || {
                self.encounters.plan_kept().names
            });
        self.encounters.run_reads(planned);
        let party = &self.party;
        let copy = self.encounters.run_copy_label();
        if let Some(run) = self.encounters.run_mut() {
            run.copy_label = copy;
            run.account_status = Some(self.settings.connection_status());
            run.recording_notice = self.sessions.run_notice();
            let panel = self.lookup.place() == lookup::Place::Panel || self.sessions.notes_open;
            // Beside a panel, a letter is the next word typed, never a command. A click
            // on Next turn moves the caret, so stray typing must not change the run.
            run.lookup_open = panel;
            // The run hands Amount's letters to the note only while the Notes panel shows a
            // note that takes them: no words wait for a note that is not there.
            run.notes_open = self.sessions.notes_open && self.sessions.gv_panel_takes_words();
            // A wide window has room for both, so the stat block stays.
            // The roster comes first. The stat block stays only with room for both.
            let stat_block = design::side_panel_width(window);
            run.hide_panel = panel && room - stat_block < design::RUN_COMPACT.max_width;
            run.content = self.lookup.index();
            let sheet = run.wanted_sheet().and_then(|id| party.sheet(&id));
            run.set_sheet(sheet);
        }
        true
    }

    /// After the Run page drew: `closed` when the DM closed the run.
    pub(crate) fn run_page_end(&mut self, closed: bool) {
        if closed {
            self.page = self.run_origin;
            self.sessions.forget_fight();
        }
        if let Some(words) = self
            .encounters
            .run_mut()
            .and_then(|run| run.for_note.take())
        {
            self.sessions.words_for_note(words);
        }
        if self
            .encounters
            .run_mut()
            .is_some_and(|run| std::mem::take(&mut run.return_focus))
        {
            self.sessions.after_a_step_back_to_note(self.notes_gave_way);
        }
        if let Some(run) = self.encounters.run_mut()
            && std::mem::take(&mut run.close_lookup)
            && run.hide_panel
        {
            // The requested card needs its space back. Keep a reference beside
            // the card when both fit. Lookup retains its entry for reopening.
            self.sessions.notes_open = false;
            self.notes_gave_way = false;
            self.lookup.close();
        }
    }

    /// A participant's own numbers use the run's dice and Log. Other rolls are previews.
    fn route_rolls(&mut self, ctx: &StateContext) {
        let campaign = self.campaigns.active_id();
        if self
            .number_preview
            .as_ref()
            .is_some_and(|(id, _)| *id != campaign)
        {
            self.number_preview = None;
        }
        // A Cast on a spell tile with no roll: the caster concentrates on it.
        if let Some((caster, spell)) = rolls::take_cast(ctx)
            && let Some(run) = self.encounters.run_mut().filter(|_| self.page == Page::Run)
        {
            run.concentrate_on(caster, &spell);
        }
        let Some(ask) = rolls::take_ask(ctx, campaign) else {
            return;
        };
        self.number_preview = match self
            .encounters
            .run_mut()
            .filter(|_| self.page == Page::Run && ask.roller.is_some())
        {
            Some(run) => {
                run.roll_link(ask);
                None
            }
            None => rolls::preview(ctx, &ask).map(|result| (campaign, result)),
        };
    }

    /// Requests that cross pages: read beside a draft, or open an entry where it lives.
    /// What the copy dialog asked for as it drew (both UIs): the copy opens in the Library,
    /// joins the open encounter draft, or refreshes the pages that read its folder; a dialog
    /// that closed goes.
    pub(crate) fn follow_copy_dialog(&mut self, ctx: &StateContext, open: bool) {
        let Some(dialog) = &mut self.copy_dialog else {
            return;
        };
        if let Some(entry) = dialog.edit_copy.take() {
            self.library.edit_copy(entry.id);
            self.page = Page::Library;
        }
        if let Some(id) = dialog.add_to_draft.take() {
            self.encounters.add_copy_to_draft(id, dialog.name().trim());
        }
        if let Some((made, name, destination)) = dialog.made.take() {
            self.library
                .copy_made(made, name, destination, self.campaigns.active_id());
        }
        if let Some(root) = dialog.refresh.take() {
            self.library
                .refresh_destination(&root, ctx, &self.campaigns);
            self.campaign_content.refresh_destination(&root);
            self.lookup.refresh();
        }
        if !open {
            self.copy_dialog = None;
        }
    }

    /// A frame starts to draw, after its frame logic: the readers' edit forms on screen are the
    /// ones this frame draws (`world::Reader::begin_draw`).
    pub fn begin_draw(&mut self) {
        self.world_page.reader.begin_draw();
        self.lookup.reader.begin_draw();
        // The world texts' facts of this draw (`Texts::begin_draw`).
        self.world_page.reader.texts().begin_draw();
    }

    fn route(&mut self, ctx: &StateContext) {
        if let Some(target) = markdown_view::take_note_link(ctx) {
            let from = ctx.take(requests::CLICKED_READER_DOCUMENT).flatten();
            self.notes_give_way();
            self.lookup.open_note_link(&target, from.as_ref(), ctx);
        }
        if let Some(to) = markdown_view::take_destination(ctx) {
            self.notes_give_way();
            self.lookup.open_destination(&to);
            ctx.request_repaint();
        }
        if let Some((package, entry)) = ctx.take(requests::USE_PACKAGE_ENTRY)
            && let Some(campaign) = self.campaigns.active_campaign()
            && let Some(module) = self
                .campaigns
                .modules()
                .iter()
                .find(|module| module.id == package)
        {
            match self.campaigns.check_choice().and_then(|()| {
                content_workspace::use_in_campaign(&campaign, package, &module.name, Some(entry))
            }) {
                Ok(()) => {
                    self.library
                        .refresh_destination(&campaign.path, ctx, &self.campaigns);
                    self.campaign_content.refresh_destination(&campaign.path);
                    self.lookup.refresh();
                }
                Err(error) => {
                    self.library.report_error(error);
                }
            }
        }
        if let Some(module) = self.campaign_content.found_package.take() {
            let root = module.path.clone();
            let result = self.campaigns.restore_module(module);
            if result.is_ok() {
                self.library
                    .refresh_destination(&root, ctx, &self.campaigns);
                self.lookup.refresh();
            }
            self.campaign_content.package_restored(result);
        }
        if let Some(id) = self.campaign_content.forget_package.take() {
            let result = self.campaigns.unregister_module(id);
            if result.is_ok() {
                self.lookup.refresh();
            }
            self.campaign_content.package_restored(result);
        }
        // Issue #509: the Campaign page wrote the package choices. What Library and Lookup hold
        // of what the campaign uses is now out of date (Encounters follows its own watch of the
        // campaign document).
        if std::mem::take(&mut self.campaign_content.choices_written)
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            self.library
                .refresh_destination(&campaign.path, ctx, &self.campaigns);
            self.lookup.refresh();
        }
        if let Some(words) = markdown_view::take_lookup_link(ctx) {
            self.notes_give_way();
            self.lookup.open_words(&words);
        }
        if let Some(request) = self.library.peek.take() {
            match request {
                library::Peek::Link(id) => self.open_in_lookup(id),
                library::Peek::File(file) => self.open_library_file(&file),
            }
        }
        if let Some(id) = self.encounters.peek.take() {
            self.notes_give_way();
            self.lookup.open_creature_result(id);
        }
        if let Some(requests::LibraryRepair { path, link }) =
            ctx.take(requests::OPEN_LIBRARY_REPAIR)
        {
            if crate::world::repair_in_world(&path)
                && let Some(campaign) = self.campaigns.active_campaign()
                && let Ok(relative) = path.strip_prefix(&campaign.path)
            {
                self.world_page.reveal(
                    campaign.id,
                    crate::world::note_id(&relative.to_string_lossy().replace('\\', "/")),
                );
                self.page = Page::World;
            } else {
                self.library.repair_file_link(path, link);
                self.page = Page::Library;
            }
        }
        // Prep's `Edit encounter` names the run's encounter by its ID; the Encounters page finds
        // it in its own list. When it cannot open, the reason goes back to the run's Prep.
        if let Some(id) = ctx.take(requests::EDIT_RUN_ENCOUNTER)
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            match self.encounters.edit_from_plan(id, None, &campaign) {
                Ok(()) => self.page = Page::Encounters,
                Err(reason) => {
                    // The draft that refused it, by kind, so its words never go stale.
                    let refusal = match crate::design::first_unsaved(&self.encounters) {
                        Some(draft) => encounter_run::PrepRefusal::Draft(draft),
                        None => encounter_run::PrepRefusal::Other(reason),
                    };
                    if let Some(run) = self.encounters.run_mut() {
                        run.prep_refusal = Some(refusal);
                    }
                }
            }
        }
        // Round 30 review F3: a draft refusal ends when no draft blocks (saved, discarded, the
        // editor closed); it follows the draft that blocks now. Only while one is stored.
        if self.encounters.run().is_some_and(|run| {
            matches!(run.prep_refusal, Some(encounter_run::PrepRefusal::Draft(_)))
        }) {
            let now = crate::design::first_unsaved(&self.encounters);
            if let Some(run) = self.encounters.run_mut() {
                run.prep_refusal = now.map(encounter_run::PrepRefusal::Draft);
            }
        }
        if ctx.take(requests::OPEN_CAMPAIGN_PACKAGES).is_some() {
            self.page = Page::Campaign;
            self.set_campaign_tab(CampaignTab::Packages);
        }
        if let Some(position) = self
            .encounters
            .run_mut()
            .and_then(|run| run.lookup_request.take())
        {
            self.notes_give_way();
            self.lookup.open_position(position);
        }
        self.follow_world(ctx);
        if let Some(place) = self.timeline_page.open_place.take() {
            self.notes_give_way();
            self.lookup.open_id(place);
        }
        if std::mem::take(&mut self.campaigns.wants_encounters) {
            self.page = Page::Encounters;
            if self.encounters.list_header().new_blocked.is_none()
                && crate::design::first_unsaved(&self.encounters).is_none()
            {
                self.encounters.new_encounter();
            }
        }
        let active = self.campaigns.active_campaign();
        // What the Library, Campaign and Lookup hold of this file is now out of date.
        if std::mem::take(&mut self.encounters.saved)
            && let Some(campaign) = &active
        {
            self.library
                .refresh_destination(&campaign.path, ctx, &self.campaigns);
            self.campaign_content.refresh_destination(&campaign.path);
            self.lookup.refresh();
        }
        if let Some(link) = self.encounters.saved_for_plan.take() {
            self.sessions.add_saved_to_plan(link);
        }
        if let Some((old, new)) = self.encounters.renamed_group.take() {
            self.sessions.rename_links(&old, &new);
        }
        if let Some(ticket) = self.sessions.wants_group_undo.take() {
            self.encounters.undo_group_discard_in_plan(ticket);
        }
        if let Some(group) = self.sessions.wants_arrivals.take()
            && self.encounters.run_takes_arrivals()
        {
            self.encounters.show_arrivals(group);
            self.page = Page::Run;
        }
        if std::mem::take(&mut self.sessions.wants_new_group) {
            // The plan's New group is blocked by the same value; a refusal keeps every draft.
            let _ = self.encounters.new_group_in_plan();
        }
        if let Some(path) = self.sessions.wants_group.take()
            && let Some(campaign) = &active
        {
            match self.encounters.open_group_in_plan(&path, campaign) {
                encounters::PlanOpen::Opened => {}
                // B4 review F1: the plan paints why under the group's line.
                encounters::PlanOpen::Refused(_) => {
                    self.sessions.plan_group_refused = self
                        .encounters
                        .plan_group_id(&path)
                        .map(|id| (self.sessions.selected_id(), id));
                }
                encounters::PlanOpen::Failed => self.page = Page::Encounters,
            }
        }
        // The end events of the plan's refusal, on any page, read only while one is stored
        // (B4b N1): another session is selected; nothing unsaved refuses any more (saved,
        // discarded, campaign changed); or a new read of the campaign lost the group (B4c F2,
        // also while the plan is not drawn). B4c F1: an unchanged campaign read compares no draft.
        match self.sessions.plan_group_refused {
            Some((session, group))
                if session != self.sessions.selected_id()
                    || !self.encounters.plan_refusal_stands(group) =>
            {
                self.sessions.plan_group_refused = None;
                self.encounters.forget_plan_refusal();
            }
            Some(_) => {}
            None => self.encounters.forget_plan_refusal(),
        }
        // The editor's way back belongs to its route: leaving the editor another way ends it.
        if self.page != Page::Encounters {
            self.encounters.end_session_route();
        }
        if let Some(session) = self.encounters.wants_session.take() {
            // Through the Session page's own guards for an unsaved note.
            self.sessions.select(Some(session));
            self.page = Page::Sessions;
        }
        if std::mem::take(&mut self.sessions.wants_campaign_link) {
            self.page = Page::Campaign;
            self.set_campaign_tab(CampaignTab::Link);
        }
        if std::mem::take(&mut self.trackers.wants_rules) {
            self.page = Page::Campaign;
            self.set_campaign_tab(CampaignTab::RunSettings);
        }
        if std::mem::take(&mut self.trackers.wants_house_rule_note) {
            self.make_house_rule_note();
        }
        if std::mem::take(&mut self.encounters.wants_run_folder) {
            self.page = Page::Campaign;
            self.set_campaign_tab(CampaignTab::Link);
            self.encounters.want_run_folder_focus();
        }
        let asker = self.plan_asker.take();
        if let Some(campaign) = &active {
            if std::mem::take(&mut self.sessions.wants_runs_refresh) {
                self.encounters.read_runs_again(campaign);
            }
            let asked = self.sessions.wants_fight.is_some()
                || self.sessions.wants_saved_run.is_some()
                || self.sessions.wants_continue.is_some();
            if let Some(path) = self.sessions.wants_fight.take() {
                self.encounters
                    .run_path(&path, campaign, self.campaigns.modules());
            }
            if let Some(path) = self.sessions.wants_saved_run.take() {
                self.encounters.open_saved_run(&path, campaign);
            }
            if let Some(path) = self.sessions.wants_continue.take() {
                self.encounters.continue_saved_run(&path, campaign);
            }
            if let Some(fight) = self.sessions.wants_start_fight.take() {
                self.start_fight_with(&fight);
            }
            if let Some(log) = self.sessions.wants_log.take() {
                self.notes_give_way();
                self.lookup.open_id(log.entry);
                self.lookup.reader.open_scene_log(
                    (campaign.id, log.entry),
                    &log.name,
                    &log.words,
                    log.session,
                );
            }
            // Give the answer to the plan or tile that asked to open the fight.
            if asked && asker.is_none() && self.page == Page::Sessions {
                let why = (!self.encounters.go_to_run)
                    .then(|| self.encounters.take_refusal())
                    .flatten();
                if !self.encounters.go_to_run && why.is_none() {
                    // Whole run opened the read-only record in History.
                    self.page = Page::Encounters;
                }
                self.sessions.plan_fight_answer(why);
            } else if asked && !self.encounters.go_to_run {
                match asker {
                    Some(key) => {
                        let words = screen::FreeWords::of(
                            self.encounters
                                .take_refusal()
                                .unwrap_or_else(|| "The fight did not start.".to_owned()),
                        );
                        self.screen.refused(&key, words);
                    }
                    None => self.page = Page::Encounters,
                }
            }
        }
        if std::mem::take(&mut self.sessions.wants_encounters) {
            self.page = Page::Encounters;
        }
        if std::mem::take(&mut self.sessions.wants_new_fight) {
            // Refused while a draft is unsaved; Encounters shows that draft and why.
            let _ = self.encounters.new_from_plan(self.sessions.selected_id());
            self.page = Page::Encounters;
        }
        if let Some(id) = self.sessions.wants_edit_encounter.take()
            && let Some(campaign) = &active
        {
            match self
                .encounters
                .edit_from_plan(id, self.sessions.selected_id(), campaign)
            {
                Ok(()) => self.page = Page::Encounters,
                Err(why) => self.sessions.encounter_not_opened(why),
            }
        }
        if std::mem::take(&mut self.sessions.wants_back_to_run)
            || std::mem::take(&mut self.timeline_page.wants_back_to_run)
        {
            self.page = Page::Run;
        }
        if let Some(id) = self.campaign_content.open_lookup.take() {
            self.lookup.open_id(id);
        }
        if std::mem::take(&mut self.sessions.wants_content_refresh) {
            self.lookup.refresh();
            self.lookup.files_changed = true;
        }
        let sessions = self.sessions.take_index_change();
        if sessions != lookup::Changed::Nothing {
            self.lookup.files_written(sessions);
            ctx.request_repaint();
        }
        if let Some(id) = self.sessions.wants_lookup_id.take() {
            self.notes_give_way();
            self.lookup.open_id(id);
        }
        if let Some(to) = self.sessions.wants_destination.take() {
            self.notes_give_way();
            self.lookup.open_destination(&to);
        }
        if std::mem::take(&mut self.encounters.go_to_run) {
            if std::mem::take(&mut self.encounters.run_from_session) {
                self.run_origin = Page::Sessions;
            } else if self.page != Page::Run {
                self.run_origin = self.page;
            }
            self.page = Page::Run;
        }
        if ctx.take(requests::OPEN_ACCOUNT_SETTINGS).unwrap_or(false) {
            self.page = Page::Settings;
            self.settings_tab = SettingsTab::default();
            self.settings.focus_sign_in();
        }
        if let Some(run) = self.encounters.run_mut() {
            // An act that makes an ended fight live again goes by the rule, with the Timeline
            // as it is now.
            if let Some(act) = run.wants_unend.take() {
                run.unend(act, &mut self.timeline);
                ctx.request_repaint();
            }
            if std::mem::take(&mut run.wants_sign_in) {
                self.page = Page::Settings;
                self.settings_tab = SettingsTab::default();
                self.settings.focus_sign_in();
            }
            let new_group = std::mem::take(&mut run.wants_new_group);
            let packages = std::mem::take(&mut run.wants_packages);
            let group = run.wants_group_editor.take();
            if packages {
                self.page = Page::Campaign;
                self.set_campaign_tab(CampaignTab::Packages);
            }
            if let Some(path) = group
                && let Some(campaign) = &active
            {
                let _ = self.encounters.open_group_in_plan(&path, campaign);
                self.page = Page::Encounters;
            }
            if new_group {
                let _ = self.encounters.new_group_in_plan();
                self.page = Page::Encounters;
            }
        }
        if std::mem::take(&mut self.party_page.wants_settings) {
            self.settings_tab = SettingsTab::Account;
            self.settings.focus_sign_in();
            self.page = Page::Settings;
            self.settings_tab = SettingsTab::Account;
            self.settings.focus_sign_in();
        }
        if std::mem::take(&mut self.party_page.wants_link_page) {
            self.page = Page::Campaign;
            self.set_campaign_tab(CampaignTab::Link);
        }
        if std::mem::take(&mut self.sessions.wants_sessions_page) {
            self.page = Page::Sessions;
        }
        if std::mem::take(&mut self.sessions.wants_recording_input) {
            self.page = Page::Settings;
            self.settings_tab = SettingsTab::Recording;
            self.processing.focus_input = true;
        }
        if std::mem::take(&mut self.sessions.wants_processing_settings) {
            self.page = Page::Settings;
            self.settings_tab = SettingsTab::Recording;
            self.processing.focus_key = self.sessions.wants_processing_key.take();
        }
        if let Some(id) = self
            .sessions
            .wants_event
            .take()
            .or_else(|| self.trackers.wants_event.take())
        {
            self.timeline_page.reveal(&id, &self.timeline);
            self.page = Page::Timeline;
        }
        if std::mem::take(&mut self.timeline_page.play_current) {
            self.sessions.play_current();
        }
        if let Some(session) = self.timeline_page.open_session.take() {
            self.sessions.open(session);
            self.page = Page::Sessions;
        }
        if let Some(root) = self.sessions.manifest_changed.take() {
            self.campaign_content.refresh_destination(&root);
            self.timeline.open(None);
        }
        if let Some(source) = self.library.copy.take() {
            let mut dialog = copy_dialog::CopyDialog::new(source, &self.campaigns, ctx);
            if let Some(package) = self.library.copy_to_package.take() {
                dialog.prefer_package(package);
            }
            self.copy_dialog = Some(dialog);
        }
        match self.lookup.open_written.take() {
            Some(lookup::WrittenIn::Session(id)) => {
                self.sessions.open(id);
                self.page = Page::Sessions;
            }
            Some(lookup::WrittenIn::Event(id)) => {
                self.timeline_page.reveal(&id, &self.timeline);
                self.page = Page::Timeline;
            }
            None => {}
        }
        if let Some(entry) = self.lookup.open_in_library.take() {
            // Lookup offers this for typed World notes and plain ones alike.
            if (entry.kind == "world" || entry.kind == world::NOTE_KIND)
                && let Some(campaign) = self.campaigns.active_campaign()
            {
                self.world_page.reveal(campaign.id, entry.id);
                self.lookup.close();
                self.page = Page::World;
            } else if !self.library.dirty() {
                self.page = Page::Library;
                let file = self.lookup.index().and_then(|index| {
                    let lookup::panel_view::Showing::Entry(at) = self.lookup.showing() else {
                        return None;
                    };
                    index.entry_file(at)
                });
                self.library
                    .read_from_lookup(file, &entry, self.campaigns.active_id());
                self.lookup.close();
            }
        }
    }
}

/// The app's frame logic that draws nothing (`gui::SplatRoot` calls it each frame).
impl Splat {
    /// Look at the campaign's files again at the next frame, as when the window gets the focus
    /// back (an edit in another app, a sync): Lookup's index and the open session note.
    pub fn check_files(&mut self) {
        self.lookup.check_files();
        self.sessions.check_files();
        self.party.by_hand.reload();
    }

    /// Poll background work (sign-in, D&D Beyond, art, Lookup's index, encounters, processing,
    /// sessions, trackers) and follow the open run into the Timeline. Returns the account's
    /// session epoch and session.
    fn poll_background(&mut self, ctx: &StateContext) -> (u64, Option<auth::Session>) {
        self.settings.poll(ctx);
        let (epoch, session) = self.settings.campaign_session();
        self.dndbeyond.begin_frame();
        self.dndbeyond
            .poll(ctx, epoch, session.is_some(), &mut self.campaigns);
        self.art.poll(ctx, self.campaigns.modules());
        if ctx.take(requests::ENCOUNTER_IDENTITY_CHANGED).is_some() {
            self.lookup.refresh();
            self.lookup.files_changed = true;
        }
        let activated = ctx.take(requests::WINDOW_ACTIVATED).is_some();
        if activated {
            self.check_files();
        }
        let root = self
            .campaigns
            .active_campaign()
            .map(|campaign| campaign.path);
        self.screen
            .follow(root.as_deref(), self.page == Page::Screen, activated, ctx);
        // A file rename whose check is done writes its files, and the next index takes them in;
        // one that an outside change refused has the files checked, so the next press reads it.
        let open = self.campaigns.active_campaign();
        let others_unsaved = self.sessions.has_unsaved_words();
        let ends = [&mut self.world_page.reader, &mut self.lookup.reader]
            .map(|reader| reader.follow_rename(open.as_ref(), others_unsaved));
        for end in ends {
            match end {
                Some(world::model::RenameEnd::Written) => {
                    self.lookup.files_written(lookup::Changed::Everything);
                }
                Some(world::model::RenameEnd::Refused) => self.lookup.check_files(),
                None => {}
            }
        }
        self.lookup.poll(ctx, &self.campaigns);
        // The portraits of the members made by hand, found through the index's images: only
        // when the index or the members changed.
        let index = self.lookup.index();
        self.party
            .by_hand
            .find_portraits(index.as_ref().map(|index| index.generation()), |text| {
                index.as_ref()?.portrait(text)
            });
        if std::mem::take(&mut self.lookup.files_changed) {
            let roots: Vec<_> = self
                .campaigns
                .modules()
                .iter()
                .map(|m| m.path.clone())
                .chain(self.campaigns.active_campaign().map(|c| c.path))
                .collect();
            for root in roots {
                self.library
                    .refresh_destination(&root, ctx, &self.campaigns);
                self.campaign_content.refresh_destination(&root);
                self.encounters.refresh_content(ctx, &self.campaigns, &root);
            }
        }
        ctx.put(requests::LINK_INDEX, self.lookup.index());
        self.encounters.poll(ctx, &self.campaigns);
        self.lookup.library_draft = self.library.dirty();
        let running = self
            .encounters
            .run()
            .is_some_and(|run| run.state.phase == encounter_run::Phase::Running);
        // The final step belongs to the outgoing fight. The session poll can
        // release its interrupted or unassigned destination before we write it.
        let closing_owner =
            (self.sessions.run_open && !running).then(|| self.sessions.run_destination());
        self.sessions.run_open = running;
        // Remove's Undo in the Library belongs to the campaign that was open: a switch ends it at
        // once, on whichever page.
        self.library
            .note_campaign(self.campaigns.active_campaign().map(|campaign| campaign.id));
        self.processing.poll(ctx);
        self.processing.recording_now = self.sessions.recording();
        let open = self.campaigns.active_campaign();
        self.timeline.run_open = self.encounters.has_run();
        self.sessions.poll(ctx, open.as_ref(), &mut self.timeline);
        self.sessions
            .expire_event_link_undo(self.page == Page::Timeline, &self.timeline);
        let playing = self.sessions.played_session();
        if self.roll_session != playing {
            self.party.reader.session_changed();
            self.roll_session = playing;
        }
        let played = match playing {
            sessions::page::Played::Session(id) => Some(id),
            _ => None,
        };
        trackers::poll(
            &mut self.trackers,
            self.lookup.index(),
            open.as_ref(),
            played,
            &self.timeline,
        );
        self.old_session = self.sessions.current_dated().is_some();
        let fact = self.encounters.run().map(encounter_run::Run::timeline_fact);
        if fact != self.run_fact {
            // A failed first write may be the only record of this run’s event.
            // Restore it before record_change decides whether to add a new one.
            if self.run_fact.is_none()
                && let Some(drafts) = self.recovery.drafts_mut()
                && drafts.campaign() == self.campaigns.active_id()
            {
                self.timeline.recover(drafts);
            }
            match &fact {
                Some(fact) => {
                    let road = self.road_of_entering_fight(fact);
                    self.timeline.record_change(
                        self.run_fact.as_ref(),
                        fact,
                        closing_owner.unwrap_or_else(|| self.sessions.run_destination()),
                        road.as_ref().map(|(_, within)| within),
                    );
                    if let Some((mark, _)) = &road {
                        self.confirm_road(fact, mark);
                    }
                }
                // The run closed, so its last result goes to the file now and not after the
                // pause.
                None => self.timeline.save(),
            }
            self.run_fact = fact;
        }
        // Continue fight is for the fight that was played last. An ended fight on screen is
        // told whether it is that fight, when the Timeline or that fight changed.
        self.encounters.follow_continue_rule(&self.timeline);
        self.update_carry();
        self.sessions.open_run = self.run_fact.as_ref().and_then(|fact| {
            let event = self
                .timeline
                .events()
                .iter()
                .find(|e| e.run == Some(fact.id))?;
            Some((fact.name.clone(), event.own_session()?))
        });
        self.sessions.open_run_id = self.run_fact.as_ref().map(|fact| fact.id);
        (epoch, session)
    }

    /// Party sync and the run's D&D Beyond sync, for the account's session.
    fn sync_party(&mut self, ctx: &StateContext, epoch: u64, session: Option<auth::Session>) {
        let active = self.campaigns.active_campaign();
        self.party
            .by_hand
            .sync(active.as_ref().map(|c| (c.id, c.path.clone())));
        let rested = self.party.sync(
            ctx,
            epoch,
            active.as_ref(),
            session.clone(),
            self.page == Page::Party,
        );
        if rested {
            self.carry_key = None;
        }
        if self.settings.account() == settings::Account::RefreshFailing {
            self.party.reader.refresh_failed();
        }
        self.follow_rests();
        self.encounters
            .tick_sync(ctx, session, epoch, active.as_ref());
    }

    /// What follows a change of page: a length typed on the page left is settled, notices end,
    /// and the keyboard goes back to the open note. The page left, when the page changed: the
    /// window ends what its own state holds for it (the DM screen's tiles,
    /// `gui::pages::screen::tiles_hidden`).
    fn follow_page_change(&mut self) -> Option<Page> {
        // Coming back to a page beside the open note, the keyboard goes back to the note.
        if self.page != self.shown_page {
            self.number_preview = None;
            // A length typed on the page the DM left is the journey's now, as at focus loss.
            timeline::checks::settle_length(&mut self.timeline, None);
            self.encounters.clear_notice();
            self.sessions.clear_notice();
            self.world_page.reader.clear_notice();
            let left = self.shown_page;
            // Leaving a stop question without answering cancels the question.
            // Never leave another page's sync paused behind a hidden dialog.
            if left == Page::Party {
                self.party.answer_stop(false);
            } else if left == Page::Run
                && let Some(run) = self.encounters.run_mut()
            {
                run.answer_stop(false);
            }
            if left == Page::Library {
                self.library.cancel_lookup();
            }
            let from_sessions = left == Page::Sessions;
            self.shown_page = self.page;
            if from_sessions {
                // The note can have changed there, so an old caret could land inside a line.
                self.sessions.fresh_focus_in_panel();
            } else if self.page != Page::Sessions {
                self.sessions.return_focus_to_note();
            }
            return Some(left);
        }
        None
    }
}

impl Splat {}
