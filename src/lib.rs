//! The app's state and its frame logic. `gui` draws it.
use crate::state_context::StateContext;
#[doc(hidden)]
pub use design::outcome;
pub use splat_character::{character, memo};
pub use splat_content::content;
pub use splat_execution::execution;

extern crate self as splat;

// The GUI tests run many app instances at once. With glibc's malloc they used more memory and
// CPU.
#[cfg(all(test, not(target_env = "msvc")))]
#[global_allocator]
static TEST_ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

pub mod auth {
    pub use splat_content_ui::auth::{Login, Session, connect};
}
mod commands;
#[cfg(test)]
mod content_integration_tests;
#[path = "design/app.rs"]
mod design;
#[cfg(test)]
mod fixtures;
mod gui;
mod places;
mod recovery;
mod rests;
mod screen;
mod settings;
mod touchpad;
#[path = "trackers/app.rs"]
mod trackers;
mod ui_state;
mod unsaved;
// The parts of `design` that only their compile-fail doc tests name.
#[doc(hidden)]
pub use design::{fact, layout};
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
use splat_campaign_packages::campaign_content;
use splat_content_ui::rolls;
use splat_content_ui::{
    art, campaigns, canvas, content_workspace, copy_dialog, dndbeyond, hermetic,
};
use splat_content_ui::{
    history, lookup, lookup::card::Destination, markdown_view, matching, persistence, requests,
    requests::Ask, roll_table,
};
#[cfg(test)]
use splat_content_ui::{sheet_writer, test_support};
pub use splat_design::{choice, create_reasons, lead, sentence, state_context, word};
#[cfg(test)]
use splat_encounters_ui::encounter_settings;
use splat_encounters_ui::encounter_settings::CombatFolder;
use splat_encounters_ui::{encounter_run, encounters};
use splat_library_page::library;
#[cfg(test)]
use splat_party::combat_sync;
use splat_party::party;
#[cfg(test)]
use splat_sessions_ui::recording;
use splat_sessions_ui::{credentials, processing, sessions, sessions::page::PlanAct, timeline};
use unsaved::SettingsForm;
mod world {
    pub use splat_content_ui::world::*;
    pub use splat_world_page::page;
}
pub use gui::gallery::run as run_gallery;

use std::path::Path;
use uuid::Uuid;

/// Run a command when there are arguments, else the window. One window for each computer.
pub fn run() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        std::process::exit(commands::run(&args, &mut std::io::stdout().lock()));
    }
    let dirs = directories::ProjectDirs::from("", "", "splat");
    let lock = dirs.map(|dirs| dirs.config_dir().join("instance.lock"));
    match lock
        .map(|path| ui_state::InstanceLock::acquire(&path))
        .transpose()
    {
        Ok(_held) => gui::run(),
        Err(error) => {
            let dialog = rfd::MessageDialog::new().set_title("Splat did not start");
            dialog.set_description(error).show();
        }
    }
}

struct Splat {
    page: Page,
    campaign_tabs: std::collections::HashMap<Uuid, CampaignTab>,
    settings_tab: SettingsTab,
    encounter_section: EncounterSection,
    encounter_search_origin: Option<EncounterSection>,
    /// A chosen sheet takes priority over inventory when only one fits.
    party_sheet_open: bool,
    touchpad_speed: touchpad::TouchpadSpeed,
    shown_page: Page,
    rail_preview: Option<(Option<Uuid>, rolls::RailPreview)>,
    /// Notes closed for Lookup. They come back when it closes.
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
    roll_session: sessions::page::Played,
    rests: rests::Rests,
    encounters: encounters::Encounters,
    lookup: lookup::Lookup,
    trackers: trackers::Trackers,
    /// The events that `Add to Timeline` made from a tracker act.
    tracker_events: design::Acts<Splat>,
    sessions: sessions::page::Sessions,
    timeline: timeline::Book,
    timeline_page: timeline::page::TimelinePage,
    world_notes: world::texts::WorldNotes,
    world_page: world::page::WorldPage,
    processing: processing::settings::ProcessingSettings,
    /// Where Close fight goes.
    run_origin: Page,
    carry_key: Option<CarryKey>,
    /// New events and runs go to a session dated before today.
    old_session: bool,
    art: art::Loader,
    ui_store: ui_state::Store,
    recovery: recovery::Recovery,
    screen: screen::DmScreen,
    screen_kept: screen::Kept,
}

/// The session, the Timeline, an open fight, the saved runs, and whether their folder is known.
type CarryKey = (
    Option<Uuid>,
    design::memo::Revision,
    bool,
    design::memo::Revision,
    bool,
);

impl library::Desk for Splat {
    fn library(&mut self) -> (&mut library::Library, &mut campaigns::Campaigns) {
        (&mut self.library, &mut self.campaigns)
    }

    fn draft_uses(&self, creature: Uuid) -> bool {
        self.encounters.draft_uses_creature(creature)
    }
}

impl Default for Splat {
    fn default() -> Self {
        let world_notes = world::texts::WorldNotes::default();
        Self {
            page: Default::default(),
            campaign_tabs: Default::default(),
            settings_tab: SettingsTab::default(),
            encounter_section: EncounterSection::default(),
            encounter_search_origin: None,
            party_sheet_open: false,
            touchpad_speed: touchpad::TouchpadSpeed::default(),
            shown_page: Default::default(),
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
            roll_session: sessions::page::Played::No,
            rests: Default::default(),
            encounters: encounters::Encounters::with_world_notes(&world_notes),
            lookup: lookup::Lookup::with_world_notes(&world_notes),
            trackers: trackers::Trackers::with_ids(hermetic::new_uuid),
            tracker_events: Default::default(),
            sessions: Default::default(),
            timeline: Default::default(),
            timeline_page: Default::default(),
            world_page: world::page::WorldPage::with_world_notes(&world_notes),
            world_notes,
            processing: Default::default(),
            run_origin: Page::Encounters,
            carry_key: None,
            old_session: false,
            art: Default::default(),
            ui_store: ui_state::Store::user(),
            recovery: Default::default(),
            screen: Default::default(),
            screen_kept: Default::default(),
        }
    }
}

pub(crate) const NO_FIGHT_OPEN: &str = "No fight open";

/// Run is a page within the Encounters section.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
enum Page {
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
#[derive(Clone, PartialEq)]
enum CloseState {
    Open,
    Prompt(design::memo::Revision),
    AfterApply(Option<Box<gui::CloseReview>>),
}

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

impl Page {
    /// The name, the icon, and what the page is for.
    fn facts(self) -> (&'static str, &'static str, &'static str) {
        use gui::icons;
        match self {
            Self::Screen => (
                "DM screen",
                icons::SCREEN,
                "The DM screen keeps the party, the fight and your notes in view while you play.",
            ),
            Self::Run => (
                "Run",
                icons::ENCOUNTERS,
                "Run a fight turn by turn: whose turn it is, hit points and conditions.",
            ),
            Self::Encounters => (
                "Encounters",
                icons::ENCOUNTERS,
                "Build fights from your party and the creatures this campaign can use, then run them at the table.",
            ),
            Self::Sessions => (
                "Session",
                icons::SESSIONS,
                "Plan each session and keep its notes, from tonight’s plan to what happened.",
            ),
            Self::Timeline => (
                "Timeline",
                icons::TIMELINE,
                "Keep what happened in the story in order: days, fights, rests and travel.",
            ),
            Self::World => (
                "World",
                icons::WORLD,
                "Keep notes on the people, places and things of your world.",
            ),
            Self::Party => (
                "Party",
                icons::PARTY,
                "See your players’ characters, from D&D Beyond or made by hand.",
            ),
            Self::Library => (
                "Library",
                icons::LIBRARY,
                "Read and edit the rules, creatures, spells and items your campaigns use.",
            ),
            Self::Campaign => (
                "Campaign",
                icons::CAMPAIGN,
                "Choose what this campaign uses: its packages and rules, run settings, folder and D&D Beyond link.",
            ),
            Self::Settings => (
                "Settings",
                icons::SETTINGS,
                "Connect D&D Beyond, and add or choose your campaigns.",
            ),
        }
    }

    fn name(self) -> &'static str {
        self.facts().0
    }

    fn icon(self) -> &'static str {
        self.facts().1
    }

    /// The page's line for an empty state or for no campaign.
    pub(crate) fn says(self, then: Option<&str>) -> String {
        let purpose = self.facts().2;
        then.map_or_else(|| purpose.to_owned(), |then| format!("{purpose} {then}"))
    }

    /// With no campaign open, the shell draws the no-campaign state in the page's place.
    pub(crate) fn needs_campaign(self) -> bool {
        !matches!(self, Self::Run | Self::Library | Self::Settings)
    }

    fn from_name(name: &str) -> Option<Self> {
        let pages = gui::keys::PAGE_KEYS.iter().map(|row| row.action);
        let mut pages = pages.chain([Self::Settings]);
        pages.find(|page| page.name() == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
enum CampaignTab {
    #[default]
    Packages,
    RunSettings,
    Link,
}

impl CampaignTab {
    const ALL: [Self; 3] = [Self::Packages, Self::RunSettings, Self::Link];

    fn label(self) -> &'static str {
        match self {
            Self::Packages => "Packages",
            Self::RunSettings => "Rules and runs",
            Self::Link => "Link and folder",
        }
    }
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
enum SettingsTab {
    #[default]
    Account,
    Recording,
}

impl SettingsTab {
    const ALL: [Self; 2] = [Self::Account, Self::Recording];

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

    /// Each campaign keeps its own tab for the session.
    fn campaign_tab(&self) -> CampaignTab {
        let tab = self
            .campaigns
            .active_id()
            .and_then(|id| self.campaign_tabs.get(&id));
        tab.copied().unwrap_or_default()
    }

    fn set_campaign_tab(&mut self, tab: CampaignTab) {
        if let Some(id) = self.campaigns.active_id() {
            self.campaign_tabs.insert(id, tab);
        }
    }

    /// Restore what this computer remembers, before the first frame.
    fn restore(&mut self) -> ui_state::UiState {
        self.started = true;
        let saved = self.ui_store.load();
        let active = self.campaigns.active_campaign();
        self.recovery.open(&self.ui_store, active.as_ref());
        self.touchpad_speed = saved.touchpad_speed;
        let places = saved.session_places.get(ui_state::MAIN_WINDOW);
        self.sessions.places = places.cloned().unwrap_or_default();
        self.sessions.party_bar = saved.party_bar;
        self.party.sync_off.clone_from(&saved.party_sync_off);
        self.party.opened.clone_from(&saved.party_member);
        self.sessions.notebooks.clone_from(&saved.notebooks);
        self.screen_kept = saved.dm_screen.clone();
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

    fn ui_state_now(
        &self,
        column_widths: std::collections::BTreeMap<String, f32>,
        windows: std::collections::BTreeMap<String, ui_state::WindowPlace>,
    ) -> ui_state::UiState {
        let run = self.encounters.run();
        // With a run open, Close fight goes back to the page it began on after a restart.
        let page = if run.is_some() {
            self.run_origin
        } else {
            self.page
        };
        ui_state::UiState {
            column_widths,
            windows,
            touchpad_speed: self.touchpad_speed,
            party_bar: self.sessions.party_bar,
            party_sync_off: self.party.sync_off.clone(),
            party_member: self.party.opened.clone(),
            notebooks: self.sessions.notebooks.clone(),
            dm_screen: self.screen_kept.clone(),
            page: Some(page.name().to_owned()),
            session_places: self.ui_store.with_places(&self.sessions.places),
            open_run: run.and_then(|run| {
                Some(ui_state::OpenRun {
                    campaign: self.campaigns.active_id()?,
                    path: run.path()?.to_path_buf(),
                    owner: (run.id(), self.sessions.run_destination()),
                })
            }),
        }
    }

    fn road_fight(&mut self) -> sessions::page::RoadFight {
        sessions::page::RoadFight {
            source: self.encounters.run().map(|run| run.source),
            targets: self.encounters.plan_kept().names,
            runs: self.encounters.saved_runs(),
        }
    }

    /// A planned fight that a journey's check wrote enters the Timeline at that check.
    fn road_of_entering_fight(
        &mut self,
        fact: &timeline::RunFact,
    ) -> Option<(timeline::checks::RoadMark, timeline::Within)> {
        if fact.state != timeline::RunState::Running || self.timeline.knows_run(fact) {
            return None;
        }
        let (session, fight) = (self.sessions.current(), self.road_fight());
        let road = self
            .sessions
            .road_at_begin(&mut self.timeline, session, &fight)?;
        road.inspect_err(|why| self.tell_run(why)).ok()
    }

    fn confirm_road(&mut self, fact: &timeline::RunFact, mark: &timeline::checks::RoadMark) {
        let (session, fight) = (self.sessions.current(), self.road_fight());
        let book = &mut self.timeline;
        if let Some(why) = self
            .sessions
            .confirm_road(book, session, fact.id, &fight, mark)
        {
            self.tell_run(why);
        }
    }

    fn tell_run(&mut self, words: &str) {
        if let Some(run) = self.encounters.run_mut() {
            run.tell(words.to_owned());
        }
    }

    /// Where the party stands in the session being played, from the Timeline and the last
    /// fight's file.
    fn update_carry(&mut self) {
        let session = self.sessions.current();
        let active = self.campaigns.active_campaign();
        let directory = active
            .as_ref()
            .and_then(|campaign| self.encounters.run_directory(campaign));
        let key = (
            session,
            self.timeline.revision(),
            self.timeline.open_fight.is_some(),
            self.encounters.saved_runs_revision(),
            directory.is_some(),
        );
        if self.carry_key.as_ref() == Some(&key) {
            return;
        }
        let last = self.carry_key.replace(key);
        let switched = last.is_some_and(|last| last.0 != session)
            && (session.is_some() || self.sessions.live_place().is_none());
        let state = self.timeline.party_state(session);
        let tonight = (active.is_some() && (state.rested || !state.fights.is_empty())).then(|| {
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

    /// The page, unless it waits for a campaign.
    fn content_page(&self) -> Option<Page> {
        (!self.page.needs_campaign() || self.campaigns.active_id().is_some()).then_some(self.page)
    }

    fn blocked_switch(&self) -> Option<&'static str> {
        if self.recovery.would_lose_campaign() {
            return Some("Save your drafts before changing campaigns.");
        }
        self.campaign_lock(true)
    }

    /// An edit of the open campaign's own row, which can carry more forms than a switch.
    fn blocked_campaign_edit(&self) -> Option<&'static str> {
        self.campaign_lock(false)
    }

    /// False when the tab needs a campaign and none is open.
    fn open_tab(&mut self, target: PageTab) -> bool {
        self.page = target.page();
        match target {
            PageTab::Campaign(tab) => {
                self.set_campaign_tab(tab);
                return self.campaign_tab() == tab;
            }
            PageTab::Settings(tab) => self.settings_tab = tab,
        }
        true
    }

    fn open_campaign(&mut self, tab: CampaignTab) {
        self.open_tab(PageTab::Campaign(tab));
    }

    fn open_sign_in(&mut self) {
        self.open_tab(PageTab::Settings(SettingsTab::Account));
        self.settings.focus_sign_in();
    }

    fn readers(&mut self) -> [&mut world::Reader; 2] {
        [&mut self.world_page.reader, &mut self.lookup.reader]
    }

    /// What the readers show of the run, the session in play and the Timeline.
    fn follow_world(&mut self, ctx: &StateContext) {
        self.world_page.follow_files(&mut self.lookup);
        let mut refresh = std::mem::take(&mut self.world_page.reload);
        for changed in [
            &mut self.world_page.files.reload,
            &mut self.world_page.reader.reload,
            &mut self.lookup.reader.reload,
        ] {
            refresh.add(std::mem::take(changed));
        }
        let texts = self.world_notes.texts();
        refresh.add(texts.poll(std::time::Instant::now()));
        if texts.timer_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        #[cfg(not(test))]
        for reader in self.readers() {
            let now = std::time::Instant::now();
            reader.save_fields_due(now);
            if let Some(due) = reader.next_field_save() {
                ctx.request_repaint_after(due.saturating_duration_since(now));
            }
        }
        self.sessions
            .relink_log_sessions([&mut self.world_page.reader, &mut self.lookup.reader]);
        self.lookup.files_written(refresh);
        self.lookup.reader.beside_editor =
            self.page == Page::Encounters && self.encounters.editor_open();
        let (played, played_id) = (self.sessions.current_link(), self.sessions.gv_played());
        let day = self.timeline.shape().day_now();
        let start_blocked = self.encounters.plan_blocked();
        let run = self.encounters.run();
        let sides = run.map(|run| run.side_names());
        let in_run = run.map(|run| run.arrivals_in_run()).unwrap_or_default();
        let run_owner = self.run_owner();
        for reader in self.readers() {
            reader.played.clone_from(&played);
            reader.played_id = played_id;
            reader.start_blocked = start_blocked;
            reader.day = day;
            reader.sides.clone_from(&sides);
            reader.run_owner = run_owner;
            reader.in_run.clone_from(&in_run);
        }
        if let Some(request) = roll_table::take_roll(ctx) {
            request.settle(ctx, |roll| match self.encounters.run_mut() {
                Some(run) if !run.ended() => run.roll_table(roll),
                _ => roll_table::roll_alone(&roll),
            });
        }
    }

    fn run_owner(&self) -> Option<(Uuid, Uuid)> {
        self.campaigns
            .active_id()
            .zip(self.encounters.run().map(encounter_run::Run::id))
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

    fn close_shown_run(&mut self, campaign: &persistence::Campaign) {
        let pending = self.run_has_pending_forms();
        self.encounters.close_shown_run(campaign, pending);
    }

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
        run.add_entry_to_fight(std::sync::Arc::new(stat_block.clone()), npc)
            .err()
    }

    fn make_house_rule_note(&mut self) {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return;
        };
        match self.encounters.make_house_rule_note(&campaign) {
            Ok(_) => self.read_files_again(),
            Err(error) => {
                self.encounters.say_settings_error(error);
                self.open_campaign(CampaignTab::RunSettings);
            }
        }
    }

    fn read_files_again(&mut self) {
        self.lookup.refresh();
        self.lookup.files_changed = true;
    }

    /// Everything that reads the content folder `root` reads it again.
    fn folder_changed(&mut self, root: &Path) {
        self.library.refresh_destination(root);
        self.campaign_content.refresh_destination(root);
        self.lookup.refresh();
    }

    fn start_fight_with(&mut self, fight: &world::StartFight) {
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.encounters.start_fight_with(fight, &campaign);
            if self.encounters.go_to_run.is_none() {
                self.page = Page::Encounters;
            }
        }
    }

    fn add_tracker_act_to_timeline(&mut self) {
        let Some(made) = self.trackers.event_to_add() else {
            return;
        };
        let event = self.timeline.add(timeline::Kind::Event, made.session);
        self.timeline.edit_event(&event, |added| {
            added.title.clone_from(&made.title);
            added.notes.clone_from(&made.words);
        });
        let to = self.sessions.added_to_name(made.session);
        let runs = self.encounters.saved_runs();
        let Some(ticket) = self.timeline.record_added(&event, to.as_deref(), &runs) else {
            return;
        };
        let file = self.timeline.path().map(|path| path.to_string_lossy());
        let object = format!("{}\n{event}", file.unwrap_or_default());
        let words = format!("Added “{}” to the Timeline.", made.title);
        let undo = format!("Undo add {}", made.title);
        let (shown, added) = (event.clone(), event.clone());
        let undo_add = move |app: &mut Self| app.remove_tracker_event(&event, ticket);
        self.tracker_events.done(object, words, undo, undo_add);
        self.trackers.event_added(made.clone(), added);
        self.tracker_events.offer("Show event", move |app| {
            app.show_event(&shown);
        });
    }

    fn remove_tracker_event(
        &mut self,
        event: &str,
        ticket: design::ResultOrder,
    ) -> Result<(), String> {
        let book = &mut self.timeline;
        book.read_if_changed();
        if let Some(why) = book.unreadable() {
            return Err(why.to_owned());
        }
        if book.position(event).is_some() {
            book.undo(ticket);
        }
        if book.position(event).is_some() {
            let why = "The event stays in the Timeline, because it changed. Delete it there.";
            return Err(why.into());
        }
        book.save();
        match &book.error {
            Some(error) if book.not_saved() => Err(error.clone()),
            _ => Ok(()),
        }
    }

    fn toggle_lookup(&mut self) {
        self.in_lookup(lookup::Lookup::toggle);
    }

    /// One panel beside the page at a time.
    fn in_lookup<T>(&mut self, show: impl FnOnce(&mut lookup::Lookup) -> T) {
        self.notes_give_way();
        show(&mut self.lookup);
    }

    pub(crate) fn open_in_lookup(&mut self, id: Uuid) {
        self.in_lookup(|lookup| lookup.open_id(id));
    }

    /// The path comes before the id: two packages can hold one id.
    pub(crate) fn open_library_file(&mut self, file: &lookup::EntryFile) {
        let wait = || format!("Wait for Lookup to load before opening {}.", file.path);
        let index = self.lookup.index().ok_or_else(wait);
        match index.and_then(|index| index.at_entry_file(file)) {
            Ok(at) => self.in_lookup(|lookup| lookup.open_position(at)),
            Err(reason) => self.library.report_error(reason),
        }
    }

    fn notes_give_way(&mut self) {
        self.notes_gave_way |= self.sessions.notes_open;
        self.sessions.notes_open = false;
    }

    fn toggle_notes(&mut self) {
        let waiting = std::mem::take(&mut self.notes_gave_way);
        let on_page = self.page == Page::Sessions;
        if !on_page {
            self.lookup.close();
            if waiting {
                self.sessions.notes_come_back();
                return;
            }
        }
        self.sessions.toggle_notes(on_page);
    }

    /// Before the Run page draws. False when there is no run.
    pub(crate) fn run_page_begin(&mut self, room: f32, window: f32) -> bool {
        if !self.encounters.has_run() {
            return false;
        }
        let revision = self.encounters.plan_fights_revision();
        let names = || self.encounters.plan_kept().names;
        let planned = self.sessions.tonight_groups(revision, names);
        self.encounters.run_reads(planned);
        let copy = self.encounters.run_copy_label();
        if let Some(run) = self.encounters.run_mut() {
            run.copy_label = copy;
            run.account_status = Some(self.settings.connection_status());
            run.recording_notice = self.sessions.run_notice();
            let notes = self.sessions.notes_open;
            let panel = self.lookup.place() == lookup::Place::Panel || notes;
            // Letters go to the note only while the panel shows one that takes them.
            let takes_words = notes && self.sessions.gv_panel_takes_words();
            let left = room - design::side_panel_width(window);
            run.page
                .beside(panel, takes_words, left < design::RUN_COMPACT.max_width);
            run.content = self.lookup.index();
            let sheet = run.wanted_sheet();
            run.set_sheet(sheet.and_then(|id| self.party.reader.sheets.get(&id)));
        }
        true
    }

    pub(crate) fn run_page_end(&mut self, closed: bool) {
        if closed {
            self.page = self.run_origin;
            self.sessions.forget_fight();
        }
        let Some(run) = self.encounters.run_mut() else {
            return;
        };
        if let Some(words) = run.for_note.take() {
            self.sessions.words_for_note(words);
        }
        if run.page.focus == Some(encounter_run::FocusTarget::Side) {
            self.sessions.after_a_step_back_to_note(self.notes_gave_way);
        }
        if std::mem::take(&mut run.page.wants_side_closed) && run.page.hide_panel {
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

    fn sheet_preview(&self, ctx: &StateContext) -> Option<rolls::NumberPreview> {
        let record = self.party.sheet(self.party.selected_sheet()?)?;
        rolls::RollSource::sheet_preview(ctx, record)
    }

    fn rail_roll(&self, ctx: &StateContext) -> Option<rolls::NumberPreview> {
        self.rail_preview.as_ref()?;
        self.number_preview()
            .cloned()
            .or_else(|| self.sheet_preview(ctx))
    }

    /// A participant's own numbers use the run's dice and Log. Other rolls are previews.
    fn route_rolls(&mut self, ctx: &StateContext) {
        let campaign = self.campaigns.active_id();
        self.rail_preview.take_if(|(id, _)| *id != campaign);
        let mut run = self.encounters.run_mut().filter(|_| self.page == Page::Run);
        if let Some((caster, spell)) = rolls::take_cast(ctx)
            && let Some(run) = &mut run
        {
            run.concentrate_on(caster, &spell);
        }
        let Some(ask) = rolls::take_ask(ctx, campaign) else {
            return;
        };
        self.rail_preview = match run.filter(|_| ask.roller.is_some()) {
            Some(run) => {
                run.roll_link(ask);
                None
            }
            None => rolls::preview(ctx, &ask).map(|result| (campaign, result)),
        };
    }

    /// What the copy dialog asked for as it drew.
    pub(crate) fn follow_copy_dialog(&mut self, open: bool) {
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
        let refresh = dialog.refresh.take();
        if !open {
            self.copy_drafts.pause(dialog);
            self.copy_dialog = None;
        }
        if let Some(root) = refresh {
            self.folder_changed(&root);
        }
    }

    pub fn begin_draw(&mut self) {
        // A write from another page or a worker ends an Undo before it shows.
        let written = self.file_writes.changed();
        if written {
            self.campaigns.end_superseded();
        }
        let campaign = self.campaigns.active_campaign();
        let (campaign, index) = (campaign.as_ref(), self.lookup.index());
        for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
            reader.follow_index(campaign, index.as_ref(), written);
        }
        self.world_page
            .files
            .follow(campaign, index.as_ref(), written);
        self.world_notes.texts().begin_draw();
    }

    /// Does what the parts of the app asked of each other since the last frame.
    fn route(&mut self, ctx: &StateContext) {
        use std::mem::take;
        if let Some(link) = ctx.take(requests::PRESSED_LINK) {
            let _ = self.answer(link, ctx);
        }
        for at in 0..2 {
            for ask in take(&mut self.readers()[at].asks) {
                let joins = matches!(ask, Ask::Join(_));
                let answer = self.answer(ask, ctx);
                let reader = &mut self.readers()[at];
                match answer {
                    Err(why) => reader.acts.refuse(why),
                    Ok(()) if joins => reader.adding = None,
                    Ok(()) => {}
                }
            }
        }
        let asks = [
            &mut self.world_page.asks,
            &mut self.library.asks,
            &mut self.encounters.asks,
            &mut self.sessions.asks,
            &mut self.timeline.asks,
        ];
        // Only a reader's request can be refused.
        for ask in asks.map(take).into_iter().flatten() {
            let _ = self.answer(ask, ctx);
        }
        self.follow_world(ctx);
        self.follow_packages();
        match self.library.take_peek() {
            Some(library::Peek::Link(id)) => self.open_in_lookup(id),
            Some(library::Peek::File(file)) => self.open_library_file(&file),
            None => {}
        }
        let written = self.sessions.take_index_change();
        if written != lookup::Changed::Nothing {
            self.lookup.files_written(written);
            ctx.request_repaint();
        }
        self.follow_plan_refusal();
        if self.page == Page::Encounters {
            self.encounters.on_page();
        } else {
            self.encounters.end_session_route();
        }
        self.route_run(ctx);
        if let Some(entry) = self.encounters.go_to_run.take() {
            match entry {
                encounters::RunEntry::FromSession => self.run_origin = Page::Sessions,
                encounters::RunEntry::Open if self.page != Page::Run => self.run_origin = self.page,
                _ => {}
            }
            self.page = Page::Run;
        }
    }

    fn answer(&mut self, ask: Ask, ctx: &StateContext) -> Result<(), String> {
        let active = self.campaigns.active_campaign();
        match ask {
            Ask::Entry(id) => self.open_in_lookup(id),
            Ask::Open(Destination::Timeline(id)) | Ask::Event(id) => self.show_event(&id),
            Ask::Open(to) => {
                self.in_lookup(|lookup| lookup.open_destination(&to));
                ctx.request_repaint();
            }
            Ask::NoteLink(target, from) => {
                self.in_lookup(|lookup| lookup.open_note_link(&target, from.as_ref(), ctx));
            }
            Ask::Words(words) => self.in_lookup(|lookup| lookup.open_words(&words)),
            Ask::Find(words) => self.in_lookup(|lookup| lookup.search_for(&words)),
            Ask::Session(id) => self.open_session(id),
            Ask::BackToSession(id) => {
                self.sessions.select(Some(id));
                self.page = Page::Sessions;
            }
            Ask::SessionsPage => self.page = Page::Sessions,
            Ask::Encounters => self.page = Page::Encounters,
            Ask::NewEncounter => {
                self.page = Page::Encounters;
                if self.encounters.new_blocked().is_none()
                    && design::first_unsaved(&self.encounters).is_none()
                {
                    self.encounters.new_encounter();
                }
            }
            Ask::Rule(id) => {
                if let Some(campaign) = active {
                    self.library.refresh_destination(&campaign.path);
                    self.library.edit_copy(id);
                    self.page = Page::Library;
                }
            }
            Ask::Arrival(at) => {
                if let Some(run) = self.encounters.run_mut() {
                    run.select_arrival(at);
                    self.page = Page::Run;
                }
            }
            Ask::StartFight(fight) => self.start_fight_with(&fight),
            Ask::AddToFight(add) => {
                if let Some(index) = self.lookup.index()
                    && let Some(why) = self.add_from_reader(&index, &add)
                {
                    let run = self.encounters.run();
                    return Err(run.map_or(why.clone(), |run| refused_join(run, why)));
                }
            }
            Ask::Join(join) => {
                let same = join.run == self.run_owner();
                let run = self.encounters.run_mut().filter(|_| same);
                let run = run.ok_or("This fight is not open any more.")?;
                if let Err(why) = run.add_group(join.group, join.total) {
                    return Err(refused_join(run, why));
                }
                self.page = Page::Run;
            }
            Ask::SceneLog(log) => {
                self.open_in_lookup(log.entry);
                if let Some(campaign) = active {
                    let note = (campaign.id, log.entry);
                    let reader = &mut self.lookup.reader;
                    reader.open_scene_log(note, &log.name, &log.words, log.session);
                }
            }
            Ask::PlanLink(link) => self.sessions.add_saved_to_plan(link),
            Ask::GroupRenamed(old, new) => self.sessions.rename_links(&old, &new),
            Ask::NpcMade(campaign, made) => {
                let id = self.world_page.files.record(&campaign, made, None);
                if self.campaigns.active_id() == Some(campaign.id) {
                    self.show_in_world(id);
                    self.lookup.refresh();
                }
            }
            Ask::Copy(source) => {
                let dialog = self.copy_drafts.open(source, &self.campaigns, ctx);
                self.copy_dialog = Some(dialog);
            }
            Ask::Manifest(root) => {
                self.campaign_content.refresh_destination(&root);
                self.timeline.open(None);
            }
            Ask::CampaignWritten => {
                if let Some(campaign) = active {
                    self.folder_changed(&campaign.path);
                }
            }
            Ask::ReadFiles => self.read_files_again(),
            Ask::ReadRuns => {
                if let Some(campaign) = active {
                    self.encounters.read_runs_again(&campaign);
                }
            }
        }
        Ok(())
    }

    fn show_event(&mut self, id: &str) {
        self.timeline_page.reveal(id, &self.timeline);
        self.page = Page::Timeline;
    }

    fn open_session(&mut self, id: Uuid) {
        self.sessions.open(id);
        self.page = Page::Sessions;
    }

    fn show_in_world(&mut self, id: Uuid) {
        if let Some(campaign) = self.campaigns.active_id() {
            self.world_page.reveal(campaign, id);
            self.page = Page::World;
        }
    }

    /// `from` is the session whose plan the editor goes back to.
    fn edit_encounter(&mut self, id: Uuid, from: Option<Uuid>) -> Result<(), String> {
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.encounters.edit_from_plan(id, from, &campaign)?;
            self.page = Page::Encounters;
        }
        Ok(())
    }

    fn edit_run_encounter(&mut self, id: Uuid) {
        use encounter_run::PrepRefusal;
        let refusal = self.edit_encounter(id, None).err().map(|why| {
            design::first_unsaved(&self.encounters)
                .map_or(PrepRefusal::Other(why), PrepRefusal::Draft)
        });
        if let Some(run) = self.encounters.run_mut() {
            run.prep_refusal = refusal;
        }
    }

    fn edit_run_folder(&mut self) {
        self.open_campaign(CampaignTab::Link);
        self.encounters.want_run_folder_focus();
    }

    /// The service that `link` names, else the recording input.
    fn open_recording_settings(&mut self, link: Option<processing::settings::SettingsLink>) {
        use processing::settings::RecordingDestination;
        self.open_tab(PageTab::Settings(SettingsTab::Recording));
        let to = link.map_or(
            RecordingDestination::Input,
            RecordingDestination::Processing,
        );
        self.processing.focus_recording(to);
    }

    fn peek_creature(&mut self, id: Uuid) {
        self.in_lookup(|lookup| lookup.open_creature_result(id));
    }

    /// Opens a file with a fault on the page that repairs it.
    fn repair(&mut self, repair: requests::LibraryRepair) {
        let requests::LibraryRepair { path, link } = repair;
        let active = self.campaigns.active_campaign();
        let inside = active.filter(|_| world::repair_in_world(&path));
        let note = inside.and_then(|campaign| {
            let relative = path.strip_prefix(&campaign.path).ok()?;
            let relative = relative.to_string_lossy().replace('\\', "/");
            Some(world::note_id(&relative))
        });
        if let Some(note) = note {
            self.show_in_world(note);
        } else {
            self.library.repair_file_link(path, link);
            self.page = Page::Library;
        }
    }

    fn repair_in_world(&mut self, path: &str) {
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.world_page.press_repair(&campaign, path);
            self.lookup.close();
            self.page = Page::World;
        }
    }

    /// Lookup's generated NPC, on the World page.
    fn show_generated(&mut self) {
        if self.world_page.has_generated() {
            if let Some(name) = self.lookup.generated_name() {
                self.world_page.refuse_lookup_npc(name);
            }
        } else if let Some(card) = self.lookup.take_generated() {
            self.world_page.show_generated(card);
        }
        self.lookup.close();
        self.page = Page::World;
    }

    /// What Lookup shows of a session or an event, on its page.
    fn open_written(&mut self, place: lookup::WrittenIn, excerpt: Option<&lookup::Excerpt>) {
        match place {
            lookup::WrittenIn::Session(id) => {
                self.open_session(id);
                match excerpt {
                    Some(excerpt) => self.sessions.gv_show_excerpt(id, excerpt),
                    None => self.sessions.gv_show_match(id, self.lookup.query()),
                }
            }
            lookup::WrittenIn::Event(id) => {
                let (words, book) = (self.lookup.query(), &self.timeline);
                self.timeline_page.open_written(&id, book, words, excerpt);
                self.page = Page::Timeline;
            }
        }
    }

    fn open_from_lookup(&mut self, open: lookup::OpenEntry) {
        let campaign = self.campaigns.active_id();
        let note = open.entry.kind == "world" || open.entry.kind == world::NOTE_KIND;
        if campaign.is_some() && note {
            self.show_in_world(open.entry.id);
            if let Some(target) = open.passage {
                self.world_page.open_passage(open.entry.id, Some(target));
            }
            self.lookup.close();
        } else if !self.library.dirty() {
            self.page = Page::Library;
            self.library
                .read_from_lookup(Some(open.file), &open.entry, campaign, open.find);
            self.lookup.close();
        }
    }

    fn follow_packages(&mut self) {
        let changed = self
            .campaign_content
            .apply_package_change(&mut self.campaigns);
        let choices = std::mem::take(&mut self.campaign_content.choices_written);
        let chosen = self.campaigns.active_campaign().filter(|_| choices);
        for root in changed.into_iter().chain(chosen.map(|open| open.path)) {
            self.library.refresh_destination(&root);
            self.lookup.refresh();
        }
    }

    /// What the open run asked for.
    fn route_run(&mut self, ctx: &StateContext) {
        use encounter_run::PrepRefusal;
        let refused = self
            .encounters
            .run()
            .is_some_and(|run| matches!(run.prep_refusal, Some(PrepRefusal::Draft(_))));
        let draft = refused.then(|| design::first_unsaved(&self.encounters));
        let Some(run) = self.encounters.run_mut() else {
            return;
        };
        if let Some(draft) = draft {
            run.prep_refusal = draft.map(PrepRefusal::Draft);
        }
        if std::mem::take(&mut run.page.wants_unend) {
            run.unend(&mut self.timeline);
            ctx.request_repaint();
        }
        let page = &mut run.page;
        let sign_in = std::mem::take(&mut page.wants_sign_in);
        let packages = std::mem::take(&mut page.wants_packages);
        let (group, file) = (page.wants_group_editor.take(), page.wants_lookup.take());
        let new_group = std::mem::take(&mut page.wants_new_group);
        let new_group = new_group.then(|| page.group_search.clone());
        if let Some(file) = file
            && let Some(index) = self.lookup.index()
            && let Ok(position) = index.at_entry_file(&file)
        {
            self.in_lookup(|lookup| lookup.open_position(position));
        }
        if sign_in {
            self.open_sign_in();
        }
        if packages {
            self.open_campaign(CampaignTab::Packages);
        }
        if let Some((path, campaign)) = group.zip(self.campaigns.active_campaign()) {
            let open = encounters::ListAction::OpenGroup(path);
            self.encounters.list_act(open, &campaign);
            self.page = Page::Encounters;
        }
        if let Some(name) = new_group {
            self.encounters.new_group_from_run(&name);
            self.page = Page::Encounters;
        }
    }

    /// Does an act of the plan that belongs to another page. Gives back an act of the session.
    fn plan_act(&mut self, act: PlanAct) -> Option<PlanAct> {
        use encounters::ListAction;
        let session = self.sessions.selected_id();
        match act {
            PlanAct::StartFight(path) => {
                self.open_fight(|page, open| page.list_act(ListAction::Run(path), open));
            }
            PlanAct::Resume(run) => {
                self.open_fight(|page, open| page.list_act(ListAction::Resume(run), open));
            }
            PlanAct::ContinueFight(run) => {
                self.open_fight(|page, open| page.list_act(ListAction::ContinueFight(run), open));
            }
            PlanAct::WholeRun(path) => {
                self.open_fight(|page, open| page.open_saved_run(&path, open));
            }
            PlanAct::NewFight => {
                // Encounters shows the draft that refuses it.
                let _ = self.encounters.new_from_plan(session);
                self.page = Page::Encounters;
            }
            PlanAct::NewGroup => {
                // The same value blocks the button, so a refusal needs no words.
                let _ = self.encounters.new_group_in_plan();
                self.sessions.group_session = session;
            }
            PlanAct::EditGroup(path) => self.edit_plan_group(&path),
            PlanAct::EditEncounter(id) => {
                if let Err(why) = self.edit_encounter(id, session) {
                    self.sessions.encounter_not_opened(why);
                }
            }
            PlanAct::AddToFight(group) => {
                if self.encounters.run_takes_arrivals() {
                    self.encounters.show_arrivals(group);
                    self.page = Page::Run;
                }
            }
            PlanAct::BackToRun => self.page = Page::Run,
            PlanAct::ReadEntry(id) => self.open_in_lookup(id),
            PlanAct::OpenEventOnTimeline(id) => self.show_event(&id),
            act => return Some(act),
        }
        None
    }

    fn edit_plan_group(&mut self, path: &str) {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return;
        };
        let session = self.sessions.selected_id();
        self.sessions.group_session = session;
        match self.encounters.open_group_in_plan(path, &campaign) {
            encounters::PlanOpen::Opened => {}
            encounters::PlanOpen::Refused(_) => {
                let group = self.encounters.plan_group_id(path);
                self.sessions.plan_group_refused = group.map(|id| (session, id));
            }
            encounters::PlanOpen::Failed => self.page = Page::Encounters,
        }
    }

    /// Another session, or nothing unsaved any more, ends the refusal.
    fn follow_plan_refusal(&mut self) {
        let shown = self.sessions.selected_id();
        let encounters = &self.encounters;
        let refused = &mut self.sessions.plan_group_refused;
        refused.take_if(|(session, group)| {
            *session != shown || !encounters.plan_refusal_stands(*group)
        });
    }

    /// Opens a fight that the plan or a DM screen tile shows. A refusal shows on that page.
    fn open_fight(
        &mut self,
        open: impl FnOnce(&mut encounters::Encounters, &persistence::Campaign),
    ) {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return;
        };
        open(&mut self.encounters, &campaign);
        let started = self.encounters.go_to_run.is_some();
        let why = match started {
            true => None,
            false => self.encounters.take_refusal(),
        };
        if self.page == Page::Screen {
            if !started {
                let words = why.unwrap_or_else(|| "The fight did not start.".to_owned());
                self.screen.acts.refuse(words);
            }
            return;
        }
        if !started && why.is_none() {
            self.page = Page::Encounters;
        }
        self.sessions.plan_fight_answer(why);
    }

    /// Look at the campaign's files again at the next frame: another app can have written them.
    pub fn check_files(&mut self) {
        self.lookup.check_files();
        self.sessions.check_files();
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.encounters.read_runs_again(&campaign);
        }
        self.party.by_hand.reload();
    }

    fn poll_background(&mut self, ctx: &StateContext) {
        self.settings.poll(ctx);
        self.dndbeyond.begin_frame();
        let epoch = self.settings.account_epoch();
        let login = self.settings.login();
        self.dndbeyond.poll(ctx, epoch, login, &mut self.campaigns);
        self.art.poll(ctx, self.campaigns.modules());
        let activated = ctx.take(requests::WINDOW_ACTIVATED).is_some();
        if activated {
            self.check_files();
        }
        let open = self.campaigns.active_campaign();
        let root = open.as_ref().map(|campaign| &*campaign.path);
        self.screen
            .follow(root, self.page == Page::Screen, activated, ctx);
        self.lookup.poll(ctx, &self.campaigns);
        let index = self.lookup.index();
        let generation = index.as_ref().map(|index| index.generation());
        let members = &mut self.party.by_hand;
        members.find_portraits(generation, |text| index.as_ref()?.portrait(text));
        if std::mem::take(&mut self.lookup.files_changed) {
            let modules = self
                .campaigns
                .modules()
                .iter()
                .map(|module| module.path.clone());
            let own = self
                .campaigns
                .active_campaign()
                .map(|campaign| campaign.path);
            for root in modules.chain(own).collect::<Vec<_>>() {
                self.library.refresh_destination(&root);
                self.campaign_content.refresh_destination(&root);
                self.encounters.refresh_content(ctx, &self.campaigns, &root);
            }
        }
        ctx.put(requests::LINK_INDEX, index);
        self.encounters.poll(ctx, &self.campaigns);
        self.lookup.library_draft = self.library.dirty();
        let running = self.encounters.run();
        let running = running.filter(|run| run.state().phase == encounter_run::Phase::Running);
        let running = running.map(encounter_run::Run::id);
        // The sessions' poll can let go of a closing fight's session before it is written.
        let closing = self.sessions.running.is_some() && running.is_none();
        let closing = closing.then(|| self.sessions.run_destination());
        self.sessions.running = running;
        let open = self.campaigns.active_campaign();
        self.processing.poll(ctx);
        self.processing.recording_now = self.sessions.recording();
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
        let index = self.lookup.index();
        let trackers = &mut self.trackers;
        trackers::poll(trackers, index, open.as_ref(), played, &self.timeline);
        self.old_session = self.sessions.current_dated().is_some();
        self.follow_fight(closing);
        self.encounters.follow_continue_rule(&self.timeline);
        self.update_carry();
    }

    /// The open run's place in the Timeline.
    fn follow_fight(&mut self, closing: Option<Option<Uuid>>) {
        let fact = self.encounters.run().map(encounter_run::Run::timeline_fact);
        if fact == self.timeline.open_fight {
            return;
        }
        // A failed first write may be the only record of this run's event.
        if self.timeline.open_fight.is_none()
            && let Some(drafts) = self.recovery.drafts_mut()
            && drafts.campaign() == self.campaigns.active_id()
        {
            self.timeline.recover(drafts);
        }
        let before = self.timeline.open_fight.take();
        if let Some(fact) = &fact {
            let road = self.road_of_entering_fight(fact);
            let to = closing.unwrap_or_else(|| self.sessions.run_destination());
            let within = road.as_ref().map(|(_, within)| within);
            self.timeline
                .record_change(before.as_ref(), fact, to, within);
            if let Some((mark, _)) = &road {
                self.confirm_road(fact, mark);
            }
        } else {
            self.timeline.save();
        }
        self.timeline.open_fight = fact;
    }

    fn sync_party(&mut self, ctx: &StateContext) {
        let active = self.campaigns.active_campaign();
        let folder = active
            .as_ref()
            .map(|campaign| (campaign.id, campaign.path.clone()));
        self.party.by_hand.sync(folder);
        let (login, shown) = (self.settings.login(), self.page == Page::Party);
        if self.party.sync(ctx, active.as_ref(), login, shown) {
            self.carry_key = None;
        }
        if self.settings.account() == settings::Account::RefreshFailing {
            self.party.reader.refresh_failed();
        }
        self.follow_rests();
        let login = self.settings.login();
        self.encounters
            .tick_sync(ctx, login, active.as_ref(), &mut self.party);
    }

    /// What a change of page ends. Returns the page left.
    fn follow_page_change(&mut self) -> Option<Page> {
        if self.page == self.shown_page {
            return None;
        }
        let left = std::mem::replace(&mut self.shown_page, self.page);
        self.rail_preview = None;
        self.sessions.clear_notice();
        match left {
            // Sync never stays paused behind a question that no page shows.
            Page::Party => self.party.answer_stop(false),
            Page::Run => {
                if let Some(run) = self.encounters.run_mut() {
                    run.answer_stop(false);
                }
            }
            Page::Library => self.library.cancel_lookup(),
            _ => {}
        }
        if left == Page::Sessions {
            // The note can have changed there, so an old caret could be inside a line.
            self.sessions.fresh_focus_in_panel();
        } else if self.page != Page::Sessions {
            self.sessions.return_focus_to_note();
        }
        Some(left)
    }
}

fn refused_join(run: &encounter_run::Run, reason: String) -> String {
    match run.save_problem() {
        Some(problem) if problem != reason => {
            format!("{reason} The fight is not saved. {problem}")
        }
        _ => reason,
    }
}
