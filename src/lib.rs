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
    pub use splat_content_ui::auth::{Login, Session, connect};
}
use splat_campaign_packages::campaign_content;
use splat_content_ui::campaigns;
use splat_content_ui::canvas;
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

pub use gui::gallery::run as run_gallery;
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
    rail_preview: Option<(Option<uuid::Uuid>, rolls::RailPreview)>,
    /// Notes closed for Lookup, and they come back with it closed.
    notes_gave_way: bool,
    started: bool,
    close_state: CloseState,
    file_writes: splat_campaign::changes::FileWrites,
    library: library::Library,
    campaign_content: campaign_content::CampaignContent,
    copy_dialog: Option<copy_dialog::CopyDialog>,
    copy_drafts: copy_dialog::CopyDrafts,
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
    world_notes: world::texts::WorldNotes,
    world_page: world::page::WorldPage,
    processing: processing::settings::ProcessingSettings,
    /// What the open run last told the timeline.
    run_fact: Option<timeline::RunFact>,
    /// Where Close fight goes: the page the run was opened from.
    run_origin: Page,
    /// What the party's carried state was last read for.
    carry_key: Option<(
        Option<uuid::Uuid>,
        design::memo::Revision,
        bool,
        design::memo::Revision,
        bool,
    )>,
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
        let world_notes = world::texts::WorldNotes::default();
        Self {
            page: Page::default(),
            campaign_tabs: Default::default(),
            settings_tab: SettingsTab::default(),
            encounter_section: EncounterSection::default(),
            encounter_search_origin: None,
            party_sheet_open: false,
            touchpad_speed: touchpad::TouchpadSpeed::default(),
            shown_page: Page::default(),
            rail_preview: None,
            notes_gave_way: false,
            started: false,
            close_state: CloseState::Open,
            file_writes: Default::default(),
            library: library::Library::default(),
            campaign_content: Default::default(),
            copy_dialog: None,
            copy_drafts: Default::default(),
            settings: Default::default(),
            campaigns: Default::default(),
            dndbeyond: Default::default(),
            party: Default::default(),
            sheet_names: Default::default(),
            roll_session: sessions::page::Played::No,
            party_page: Default::default(),
            rests: Default::default(),
            encounters: encounters::Encounters::with_world_notes(&world_notes),
            lookup: lookup::Lookup::with_world_notes(&world_notes),
            trackers: trackers::Trackers::with_ids(hermetic::new_uuid),
            sessions: Default::default(),
            timeline: Default::default(),
            timeline_page: Default::default(),
            world_page: world::page::WorldPage::with_world_notes(&world_notes),
            world_notes,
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
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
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

/// A wait for Apply always ends in a fresh check of what closing would lose.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CloseState {
    Open,
    Prompt(design::memo::Revision),
    AfterApply(Option<Box<unsaved::CloseReview>>),
}

impl CloseState {
    fn prompting(&self) -> bool {
        matches!(self, Self::Prompt(_))
    }
}

/// A tab determines its page for both history and draft recovery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PageTab {
    Campaign(CampaignTab),
    Settings(SettingsTab),
}

impl PageTab {
    fn page(self) -> Page {
        match self {
            Self::Campaign(_) => Page::Campaign,
            Self::Settings(_) => Page::Settings,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Campaign(tab) => tab.label(),
            Self::Settings(tab) => tab.label(),
        }
    }
}

mod unsaved;
use unsaved::SettingsForm;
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
                if self.encounters.has_run() {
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
            self.encounters.saved_runs_revision(),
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
        let tonight = active
            .filter(|_| state.rested || !state.fights.is_empty())
            .map(|_| {
                let mut tonight = party::Tonight::new(state.rest_order, state.rested);
                for (run, name) in state.fights {
                    match self.encounters.saved_party(run) {
                        Some(values) => tonight.after_fight(run, &name, values.clone()),
                        None => tonight.missing.push(name),
                    }
                }
                tonight
            });
        let carry = self.party.set_tonight(tonight);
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

    /// During campaign setup the rail still names the page, but its data and keys are absent.
    fn content_page(&self) -> Option<Page> {
        (!self.page.needs_campaign() || self.campaigns.active_id().is_some()).then_some(self.page)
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

    /// A blocked campaign switch can keep its current tab.
    fn open_tab(&mut self, target: PageTab) -> bool {
        self.page = target.page();
        match target {
            PageTab::Campaign(tab) => {
                self.set_campaign_tab(tab);
                self.campaign_tab() == tab
            }
            PageTab::Settings(tab) => {
                self.settings_tab = tab;
                true
            }
        }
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
        if std::mem::take(&mut self.lookup.open_world_names) {
            // An unsaved NPC on the World page is never replaced. Lookup keeps its own, and the
            // World page's card shows the same help.
            if self.world_page.has_generated() {
                self.world_page.lookup_kept();
            } else if let Some(card) = self.lookup.take_generated() {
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
        if let Some((campaign, made)) = self.library.open_world_npc.take() {
            let id = self.world_page.creations.record(&campaign, made, None);
            if self.campaigns.active_id() == Some(campaign.id) {
                self.world_page.reveal(campaign.id, id);
                self.lookup.refresh();
                self.page = Page::World;
            }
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
        let texts = self.world_notes.texts();
        refresh.add(texts.poll(std::time::Instant::now()));
        if texts.timer_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        // A field due on the frame that starts play must see the new session.
        let played = self.sessions.current_link();
        let played_id = self.sessions.gv_played();
        for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
            reader.played.clone_from(&played);
            reader.played_id = played_id;
        }
        // Keep the same explicit clock control as the body editor in tests.
        // A field continues to save while its reader shows another note.
        #[cfg(not(test))]
        if let Some(index) = self.lookup.index()
            && let Some(campaign) = index.campaign.as_ref()
            && self.campaigns.active_id() == Some(campaign.id)
        {
            let now = std::time::Instant::now();
            for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
                if reader.next_field_save().is_some_and(|due| now >= due) {
                    refresh.add(reader.save_fields_due(now, &index, campaign));
                }
                if let Some(due) = reader.next_field_save() {
                    ctx.request_repaint_after(due.saturating_duration_since(now));
                }
            }
        }
        self.sessions
            .relink_log_sessions([&mut self.world_page.reader, &mut self.lookup.reader]);
        let day = timeline::day_now(self.timeline.events());
        let start_blocked = self.encounters.plan_blocked();
        // A Log line whose entry is gone waits for no one; the footer says its words.
        if let Some(index) = self.lookup.index() {
            self.world_page.reader.forget_gone_log_lines(&index);
            self.lookup.reader.forget_gone_log_lines(&index);
        }
        // An edit form in one reader holds back the other's Log field for that entry, and the
        // one save row on screen says so (ruling Q-t).
        self.lookup.reader.sync_forms(&mut self.world_page.reader);
        let mut start_fight = None;
        // A reader's `Add to fight` (round 27 FJ5), with the reader that asked, for its reason.
        let mut add_to_fight = None;
        let mut joined = None;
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
            if let Some(join) = reader.join.take() {
                if join.saved {
                    refresh.add(lookup::Changed::Everything);
                }
                if join.owner.0 == run_owner
                    && let Some(run) = self.encounters.run_mut()
                {
                    match run.add_group(join.group, join.total) {
                        Ok(()) => {
                            reader.joined(join.owner);
                            joined = Some(join.owner.1);
                            self.page = Page::Run;
                        }
                        Err(reason) => reader.refuse(join.owner.1, reason, run.save_problem()),
                    }
                }
            }
        }
        if let Some(entry) = joined {
            self.added_to_fight(entry);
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
            reader.refuse(
                add.entry,
                reason,
                self.encounters.run().and_then(|run| run.save_problem()),
            );
        }
        if let Some(request) = roll_table::take_roll(ctx) {
            request.settle(ctx, |roll| match self.encounters.run_mut() {
                Some(run) if !run.ended() => run.roll_table(roll),
                _ => roll_table::roll_alone(&roll),
            });
        }
    }

    fn run_has_pending_forms(&self) -> bool {
        let (Some(campaign), Some(run)) = (self.campaigns.active_campaign(), self.encounters.run())
        else {
            return false;
        };
        [&self.world_page.reader, &self.lookup.reader]
            .iter()
            .any(|reader| reader.has_pending_join(campaign.id, run.id()))
    }

    fn close_shown_run(&mut self, campaign: &crate::persistence::Campaign) {
        self.encounters
            .close_shown_run(campaign, self.run_has_pending_forms());
    }

    /// A recovery copy can be adopted and closed in the same press. Move the
    /// readers' forms before the caller can close the fight or checkpoint drafts.
    fn with_run_file<T>(&mut self, act: impl FnOnce(&mut encounter_run::Run) -> T) -> Option<T> {
        let run = self.encounters.run_mut()?;
        let previous = run.id();
        let result = act(run);
        if previous != run.id()
            && let Some(campaign) = self.campaigns.active_campaign()
        {
            for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
                reader.adopt_run_file(campaign.id, previous, run.id());
            }
        }
        Some(result)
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
        self.added_to_fight(add.entry);
        None
    }

    fn added_to_fight(&mut self, entry: uuid::Uuid) {
        self.world_page.reader.added_to_fight(entry);
        self.lookup.reader.added_to_fight(entry);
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
        if self.encounters.go_to_run.is_none() {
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
        if let Some((entry, title, notes)) = self.trackers.wants_timeline.take()
            && let Some(key) = self.trackers.addition_key(&entry)
            && self
                .trackers
                .newest()
                .first()
                .is_some_and(|first| first.id == entry)
            && !self.trackers.additions.contains_key(&key)
        {
            let event = self
                .timeline
                .add(timeline::Kind::Event, self.trackers.played);
            if let Some(added) = self.timeline.event_mut(&event) {
                added.title = title.clone();
                added.notes = notes;
            }
            // One Undo, owned by the event: the Timeline keeps it, and Trackers holds its ticket.
            if let Some(ticket) = self.timeline.record_added(&event) {
                self.trackers.additions.insert(
                    key,
                    trackers::Added {
                        entry,
                        event,
                        title,
                        not_saved: None,
                        ticket,
                        refused: None,
                    },
                );
            }
        }
        if let Some((entry, event)) = self.trackers.wants_undo_add.take()
            && let Some(added) = self.trackers.added_for(&entry)
            && added.event == event
        {
            self.timeline.undo_added(&added.ticket);
        }
        if self.trackers.additions.is_empty() {
            return;
        }
        let version = (
            self.timeline.acts_revision(),
            self.timeline.changes(),
            self.timeline.not_saved(),
        );
        if self.trackers.additions_seen == Some(version) {
            return;
        }
        self.trackers.additions_seen = Some(version);
        // Older direct sets can still show their own addition. The Timeline's
        // index visits each event once even when several lines have an Undo add.
        let Some(campaign) = self.trackers.campaign_root() else {
            return;
        };
        self.trackers.additions.retain(|(root, _), added| {
            if *root != campaign {
                return true;
            }
            let Some(shown) = self
                .timeline
                .event_act(&added.event)
                .filter(|act| act.value().is_added())
            else {
                return false;
            };
            added.refused = shown.refusal().cloned();
            added.not_saved = self.timeline.event_not_saved(&added.event);
            true
        });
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
        let waiting = std::mem::take(&mut self.notes_gave_way);
        if self.page != Page::Sessions {
            self.lookup.close();
            if waiting {
                self.sessions.notes_come_back();
                return;
            }
        }
        self.sessions.toggle_notes(self.page == Page::Sessions);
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

            // The run hands Amount's letters to the note only while the Notes panel shows a
            // note that takes them: no words wait for a note that is not there.
            let takes_words = self.sessions.notes_open && self.sessions.gv_panel_takes_words();
            // A wide window has room for both, so the stat block stays.
            // The roster comes first. The stat block stays only with room for both.
            let stat_block = design::side_panel_width(window);
            run.page.beside(
                panel,
                takes_words,
                room - stat_block < design::RUN_COMPACT.max_width,
            );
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
            .run()
            .is_some_and(|run| run.page.focus == Some(encounter_run::FocusTarget::Side))
        {
            self.sessions.after_a_step_back_to_note(self.notes_gave_way);
        }
        if let Some(run) = self.encounters.run_mut()
            && run.page.take_close_lookup()
            && run.page.hide_panel()
        {
            // The requested card needs its space back. Keep a reference beside
            // the card when both fit. Preserve the reference and its reading room.
            self.sessions.notes_open = false;
            self.notes_gave_way = false;
            self.lookup.make_room_for_run();
        }
    }

    fn number_preview(&self) -> Option<&rolls::NumberPreview> {
        match &self.rail_preview.as_ref()?.1 {
            rolls::RailPreview::Number(roll) => Some(roll),
            rolls::RailPreview::SelectedSheet => None,
        }
    }

    /// Both the header and the rail resolve the current character by id, even
    /// when two members have the same name and rolled the same attack.
    fn sheet_preview(&self, ctx: &StateContext) -> Option<rolls::NumberPreview> {
        let id = self.party.selected_sheet()?;
        let record = splat_party_page::most_recent_sheet(&self.party, id)?;
        rolls::RollSource::sheet_preview(ctx, record)
    }

    fn rail_roll(&self, ctx: &StateContext) -> Option<rolls::NumberPreview> {
        match &self.rail_preview.as_ref()?.1 {
            rolls::RailPreview::Number(roll) => Some(roll.clone()),
            rolls::RailPreview::SelectedSheet => self.sheet_preview(ctx),
        }
    }

    /// A participant's own numbers use the run's dice and Log. Other rolls are previews.
    fn route_rolls(&mut self, ctx: &StateContext) {
        let campaign = self.campaigns.active_id();
        if self
            .rail_preview
            .as_ref()
            .is_some_and(|(id, _)| *id != campaign)
        {
            self.rail_preview = None;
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
        self.rail_preview = match self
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
        if let Some((made, name, destination)) = dialog.made.take() {
            self.library.copy_made(made, name, destination);
        }
        if let Some(root) = dialog.refresh.take() {
            self.library
                .refresh_destination(&root, ctx, &self.campaigns);
            self.campaign_content.refresh_destination(&root);
            self.lookup.refresh();
        }
        if !open {
            self.copy_drafts.pause(dialog);
            self.copy_dialog = None;
        }
    }

    /// A frame starts to draw, after its frame logic: the readers' edit forms on screen are the
    /// ones this frame draws (`world::Reader::begin_draw`).
    pub fn begin_draw(&mut self) {
        // Also cover writes from another page or a worker before showing any Undo.
        if self.file_writes.changed() {
            self.library.end_superseded();
            self.campaigns.end_superseded();
            self.campaign_content.end_superseded();
            self.sessions.end_superseded();
            self.encounters.end_superseded();
            self.world_page.reader.end_superseded();
            self.lookup.reader.end_superseded();
            self.world_page.creations.end_superseded();
            self.world_page.files.end_superseded();
        }
        self.world_page.reader.begin_draw();
        self.lookup.reader.begin_draw();
        // The world texts' facts of this draw (`Texts::begin_draw`).
        self.world_notes.texts().begin_draw();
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
        {
            self.encounters
                .choose_entry(ctx, &campaign, &self.campaigns, package, entry);
        }
        if let Some(root) = self
            .campaign_content
            .apply_package_change(&mut self.campaigns)
        {
            self.library
                .refresh_destination(&root, ctx, &self.campaigns);
            self.lookup.refresh();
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
        if let Some(request) = self.library.take_peek() {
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
        if let Some(file) = self
            .encounters
            .run_mut()
            .and_then(|run| run.page.take_lookup())
            && let Some(index) = self.lookup.index()
            && let Ok(position) = index.at_entry_file(&file)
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
                || self.sessions.wants_resume.is_some()
                || self.sessions.wants_continue.is_some();
            if let Some(path) = self.sessions.wants_fight.take() {
                self.encounters
                    .run_path(&path, campaign, self.campaigns.modules());
            }
            if let Some(path) = self.sessions.wants_saved_run.take() {
                self.encounters.open_saved_run(&path, campaign);
            }
            if let Some(target) = self.sessions.wants_resume.take() {
                self.encounters.list_act(
                    encounters::ListAction::Resume(target),
                    campaign,
                    &self.campaigns,
                );
            }
            if let Some(target) = self.sessions.wants_continue.take() {
                self.encounters.list_act(
                    encounters::ListAction::ContinueFight(target),
                    campaign,
                    &self.campaigns,
                );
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
                let why = self
                    .encounters
                    .go_to_run
                    .is_none()
                    .then(|| self.encounters.take_refusal())
                    .flatten();
                if self.encounters.go_to_run.is_none() && why.is_none() {
                    // Whole run opened the read-only record in History.
                    self.page = Page::Encounters;
                }
                self.sessions.plan_fight_answer(why);
            } else if asked && self.encounters.go_to_run.is_none() {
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
        if let Some(entry) = self.encounters.go_to_run.take() {
            match entry {
                encounters::RunEntry::FromSession => self.run_origin = Page::Sessions,
                encounters::RunEntry::Open if self.page != Page::Run => self.run_origin = self.page,
                _ => {}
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
            if let Some(act) = run.page.take_unend() {
                run.unend(act, &mut self.timeline);
                ctx.request_repaint();
            }
            if run.page.take_sign_in() {
                self.page = Page::Settings;
                self.settings_tab = SettingsTab::default();
                self.settings.focus_sign_in();
            }
            let (new_group, packages, group) = run.page.take_group_requests();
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
            if let Some(name) = new_group {
                self.encounters.new_group_from_run(&name);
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
        if let Some(destination) = self.sessions.wants_recording_settings.take() {
            self.page = Page::Settings;
            self.settings_tab = SettingsTab::Recording;
            self.processing.focus_recording(destination);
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
            self.copy_dialog = Some(self.copy_drafts.open(
                source,
                self.library.copy_to_package.take(),
                &self.campaigns,
                ctx,
            ));
        }
        match self.lookup.open_written.take() {
            Some((lookup::WrittenIn::Session(id), excerpt)) => {
                self.sessions.open(id);
                if let Some(excerpt) = excerpt {
                    self.sessions.gv_show_excerpt(id, &excerpt);
                } else {
                    self.sessions.gv_show_match(id, self.lookup.query());
                }
                self.page = Page::Sessions;
            }
            Some((lookup::WrittenIn::Event(id), excerpt)) => {
                self.timeline_page.open_written(
                    &id,
                    &self.timeline,
                    self.lookup.query(),
                    excerpt.as_ref(),
                );
                self.page = Page::Timeline;
            }
            None => {}
        }
        if let Some(lookup::panel_view::OpenEntry {
            entry,
            file,
            passage,
            find,
        }) = self.lookup.open_in_library.take()
        {
            // Lookup offers this for typed World notes and plain ones alike.
            if (entry.kind == "world" || entry.kind == world::NOTE_KIND)
                && let Some(campaign) = self.campaigns.active_campaign()
            {
                self.world_page.reveal(campaign.id, entry.id);
                if let Some(target) = passage {
                    self.world_page.open_passage(entry.id, Some(target));
                }
                self.lookup.close();
                self.page = Page::World;
            } else if !self.library.dirty() {
                self.page = Page::Library;
                self.library
                    .read_from_lookup(Some(file), &entry, self.campaigns.active_id(), find);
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
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.encounters.read_runs_again(&campaign);
        }
        self.party.by_hand.reload();
    }

    /// Poll background work (sign-in, D&D Beyond, art, Lookup's index, encounters, processing,
    /// sessions, trackers) and follow the open run into the Timeline.
    fn poll_background(&mut self, ctx: &StateContext) {
        self.settings.poll(ctx);
        self.dndbeyond.begin_frame();
        self.dndbeyond.poll(
            ctx,
            self.settings.account_epoch(),
            self.settings.login(),
            &mut self.campaigns,
        );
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
        let mut written = lookup::Changed::Nothing;
        let mut refused = false;
        for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
            if reader.follow_rename(open.as_ref(), others_unsaved)
                == Some(world::model::RenameEnd::Refused)
            {
                refused = true;
            }
            written.add(reader.take_written_files());
        }
        self.lookup.files_written(written);
        if refused {
            self.lookup.check_files();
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
            .is_some_and(|run| run.state().phase == encounter_run::Phase::Running);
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
    }

    /// Party sync and the run's D&D Beyond sync, for the account's session.
    fn sync_party(&mut self, ctx: &StateContext) {
        let active = self.campaigns.active_campaign();
        self.party
            .by_hand
            .sync(active.as_ref().map(|c| (c.id, c.path.clone())));
        let rested = self.party.sync(
            ctx,
            active.as_ref(),
            self.settings.login(),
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
            .tick_sync(ctx, self.settings.login(), active.as_ref());
    }

    /// What follows a change of page: a length typed on the page left is settled, notices end,
    /// and the keyboard goes back to the open note. The page left, when the page changed: the
    /// window ends what its own state holds for it (the DM screen's tiles,
    /// `gui::pages::screen::tiles_hidden`).
    fn follow_page_change(&mut self) -> Option<Page> {
        // Coming back to a page beside the open note, the keyboard goes back to the note.
        if self.page != self.shown_page {
            self.rail_preview = None;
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
