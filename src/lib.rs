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
    history, lookup, markdown_view, matching, persistence, requests, roll_table,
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
use splat_sessions_ui::{credentials, processing, sessions, timeline};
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
    sheet_names: places::SheetNames,
    roll_session: sessions::page::Played,
    party_page: splat_party_page::PartyPage,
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
    /// The DM screen asked for this frame's fight, so it also shows a refusal.
    plan_on_screen: bool,
}

/// The session, the Timeline, an open fight, the saved runs, and whether their folder is known.
type CarryKey = (
    Option<Uuid>,
    design::memo::Revision,
    bool,
    design::memo::Revision,
    bool,
);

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
            sheet_names: Default::default(),
            roll_session: sessions::page::Played::No,
            party_page: Default::default(),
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
            plan_on_screen: false,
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
            source: self.encounters.run().map(encounter_run::Run::source),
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
        let state = timeline::party_state(self.timeline.events(), session);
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
        let texts = self.world_notes.texts();
        refresh.add(texts.poll(std::time::Instant::now()));
        if texts.timer_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let played = self.sessions.current_link();
        let played_id = self.sessions.gv_played();
        for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
            reader.played.clone_from(&played);
            reader.played_id = played_id;
        }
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
        if let Some(index) = self.lookup.index() {
            self.world_page.reader.forget_gone_log_lines(&index);
            self.lookup.reader.forget_gone_log_lines(&index);
        }
        let mut start_fight = None;
        let mut add_to_fight = None;
        let mut joined = None;
        let run_owner = self
            .encounters
            .run()
            .map(|run| run.id())
            .and_then(|run| Some((self.campaigns.active_campaign()?.id, run)));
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
    fn folder_changed(&mut self, root: &Path, ctx: &StateContext) {
        self.library.refresh_destination(root, ctx, &self.campaigns);
        self.campaign_content.refresh_destination(root);
        self.lookup.refresh();
    }

    fn start_fight_with(&mut self, fight: &world::StartFight) {
        if let Some(campaign) = self.campaigns.active_campaign() {
            let modules = self.campaigns.modules();
            self.encounters.start_fight_with(fight, &campaign, modules);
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
        let shown = event.clone();
        self.tracker_events.done(object, words, undo, move |app| {
            app.remove_tracker_event(&event, ticket)?;
            app.trackers.event_removed(&made);
            Ok(())
        });
        self.tracker_events.offer("Show event", move |app| {
            app.trackers.wants_event = Some(shown.clone());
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
        self.to_lookup(lookup::Lookup::toggle);
    }

    /// One panel beside the page at a time.
    fn to_lookup<T>(&mut self, show: impl FnOnce(&mut lookup::Lookup) -> T) {
        self.notes_give_way();
        show(&mut self.lookup);
    }

    pub(crate) fn open_in_lookup(&mut self, id: Uuid) {
        self.to_lookup(|lookup| lookup.open_id(id));
    }

    /// The path comes before the id: two packages can hold one id.
    pub(crate) fn open_library_file(&mut self, file: &lookup::EntryFile) {
        let wait = || format!("Wait for Lookup to load before opening {}.", file.path);
        let index = self.lookup.index().ok_or_else(wait);
        match index.and_then(|index| index.at_entry_file(file)) {
            Ok(at) => self.to_lookup(|lookup| lookup.open_position(at)),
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
        if run.page.take_close_lookup() && run.page.hide_panel() {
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
        let refresh = dialog.refresh.take();
        if !open {
            self.copy_drafts.pause(dialog);
            self.copy_dialog = None;
        }
        if let Some(root) = refresh {
            self.folder_changed(&root, ctx);
        }
    }

    pub fn begin_draw(&mut self) {
        // A write from another page or a worker ends an Undo before it shows.
        if self.file_writes.changed() {
            self.library.end_superseded();
            self.campaigns.end_superseded();
            self.sessions.end_superseded();
            self.encounters.end_superseded();
            self.world_page.reader.end_superseded();
            self.lookup.reader.end_superseded();
            self.world_page.creations.end_superseded();
            self.world_page.files.end_superseded();
        }
        self.world_page.reader.begin_draw();
        self.lookup.reader.begin_draw();
        self.world_notes.texts().begin_draw();
    }

    /// Requests that cross pages.
    fn route(&mut self, ctx: &StateContext) {
        use std::mem::take;
        let active = self.campaigns.active_campaign();
        self.route_links(ctx);
        self.follow_world(ctx);
        if let Some(place) = self.timeline_page.open_place.take() {
            self.open_in_lookup(place);
        }
        if take(&mut self.campaigns.wants_encounters) {
            self.page = Page::Encounters;
            if self.encounters.list_header().new_blocked.is_none()
                && design::first_unsaved(&self.encounters).is_none()
            {
                self.encounters.new_encounter();
            }
        }
        if take(&mut self.encounters.saved)
            && let Some(campaign) = &active
        {
            self.folder_changed(&campaign.path, ctx);
        }
        if let Some(link) = self.encounters.saved_for_plan.take() {
            self.sessions.add_saved_to_plan(link);
        }
        if let Some((old, new)) = self.encounters.renamed_group.take() {
            self.sessions.rename_links(&old, &new);
        }
        self.route_plan(active.as_ref());
        if self.page != Page::Encounters {
            self.encounters.end_session_route();
        }
        if let Some(session) = self.encounters.wants_session.take() {
            self.sessions.select(Some(session));
            self.page = Page::Sessions;
        }
        if take(&mut self.trackers.wants_rules) {
            self.open_campaign(CampaignTab::RunSettings);
        }
        if take(&mut self.trackers.wants_house_rule_note) {
            self.make_house_rule_note();
        }
        if take(&mut self.encounters.wants_run_folder) {
            self.open_campaign(CampaignTab::Link);
            self.encounters.want_run_folder_focus();
        }
        let on_screen = take(&mut self.plan_on_screen);
        if let Some(campaign) = &active {
            self.route_fight(campaign, on_screen);
        }
        self.route_sessions(active.as_ref(), ctx);
        if let Some(entry) = self.encounters.go_to_run.take() {
            match entry {
                encounters::RunEntry::FromSession => self.run_origin = Page::Sessions,
                encounters::RunEntry::Open if self.page != Page::Run => self.run_origin = self.page,
                _ => {}
            }
            self.page = Page::Run;
        }
        if ctx.take(requests::OPEN_ACCOUNT_SETTINGS).unwrap_or(false) {
            self.open_sign_in();
        }
        self.route_run(active.as_ref(), ctx);
        if take(&mut self.party_page.wants_settings) {
            self.open_sign_in();
        }
        if take(&mut self.party_page.wants_link_page) {
            self.open_campaign(CampaignTab::Link);
        }
        if take(&mut self.sessions.wants_sessions_page) {
            self.page = Page::Sessions;
        }
        if let Some(destination) = self.sessions.wants_recording_settings.take() {
            self.open_tab(PageTab::Settings(SettingsTab::Recording));
            self.processing.focus_recording(destination);
        }
        let event = self.sessions.wants_event.take();
        if let Some(id) = event.or_else(|| self.trackers.wants_event.take()) {
            self.timeline_page.reveal(&id, &self.timeline);
            self.page = Page::Timeline;
        }
        if take(&mut self.timeline_page.play_current) {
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
            let package = self.library.copy_to_package.take();
            let dialog = self.copy_drafts.open(source, package, &self.campaigns, ctx);
            self.copy_dialog = Some(dialog);
        }
        self.route_lookup();
    }

    /// Links that a drawn part pressed.
    fn route_links(&mut self, ctx: &StateContext) {
        if let Some(target) = markdown_view::take_note_link(ctx) {
            let from = ctx.take(requests::CLICKED_READER_DOCUMENT).flatten();
            self.to_lookup(|lookup| lookup.open_note_link(&target, from.as_ref(), ctx));
        }
        if let Some(to) = markdown_view::take_destination(ctx) {
            self.to_lookup(|lookup| lookup.open_destination(&to));
            ctx.request_repaint();
        }
        let active = self.campaigns.active_campaign();
        if let Some((package, entry)) = ctx.take(requests::USE_PACKAGE_ENTRY)
            && let Some(campaign) = &active
        {
            self.encounters
                .choose_entry(ctx, campaign, &self.campaigns, package, entry);
        }
        let changed = self
            .campaign_content
            .apply_package_change(&mut self.campaigns);
        let choices = std::mem::take(&mut self.campaign_content.choices_written);
        let chosen = active.as_ref().filter(|_| choices);
        for root in changed
            .into_iter()
            .chain(chosen.map(|campaign| campaign.path.clone()))
        {
            self.library
                .refresh_destination(&root, ctx, &self.campaigns);
            self.lookup.refresh();
        }
        if let Some(words) = markdown_view::take_lookup_link(ctx) {
            self.to_lookup(|lookup| lookup.open_words(&words));
        }
        match self.library.take_peek() {
            Some(library::Peek::Link(id)) => self.open_in_lookup(id),
            Some(library::Peek::File(file)) => self.open_library_file(&file),
            None => {}
        }
        if let Some(id) = self.encounters.peek.take() {
            self.to_lookup(|lookup| lookup.open_creature_result(id));
        }
        if let Some(repair) = ctx.take(requests::OPEN_LIBRARY_REPAIR) {
            let requests::LibraryRepair { path, link } = repair;
            let inside = active.as_ref().filter(|_| world::repair_in_world(&path));
            let inside = inside.and_then(|campaign| {
                let relative = path.strip_prefix(&campaign.path).ok()?;
                let relative = relative.to_string_lossy().replace('\\', "/");
                Some((campaign.id, world::note_id(&relative)))
            });
            if let Some((campaign, note)) = inside {
                self.world_page.reveal(campaign, note);
                self.page = Page::World;
            } else {
                self.library.repair_file_link(path, link);
                self.page = Page::Library;
            }
        }
        if ctx.take(requests::OPEN_CAMPAIGN_PACKAGES).is_some() {
            self.open_campaign(CampaignTab::Packages);
        }
    }

    /// What the open run asked for.
    fn route_run(&mut self, active: Option<&persistence::Campaign>, ctx: &StateContext) {
        if let Some(id) = ctx.take(requests::EDIT_RUN_ENCOUNTER)
            && let Some(campaign) = active
        {
            match self.encounters.edit_from_plan(id, None, campaign) {
                Ok(()) => self.page = Page::Encounters,
                Err(reason) => {
                    let refusal = design::first_unsaved(&self.encounters).map_or(
                        encounter_run::PrepRefusal::Other(reason),
                        encounter_run::PrepRefusal::Draft,
                    );
                    if let Some(run) = self.encounters.run_mut() {
                        run.prep_refusal = Some(refusal);
                    }
                }
            }
        }
        let refused = self.encounters.run().is_some_and(|run| {
            matches!(run.prep_refusal, Some(encounter_run::PrepRefusal::Draft(_)))
        });
        let now = refused.then(|| design::first_unsaved(&self.encounters));
        let Some(run) = self.encounters.run_mut() else {
            return;
        };
        if let Some(now) = now {
            run.prep_refusal = now.map(encounter_run::PrepRefusal::Draft);
        }
        if run.page.take_unend() {
            run.unend(&mut self.timeline);
            ctx.request_repaint();
        }
        let sign_in = run.page.take_sign_in();
        let (new_group, packages, group) = run.page.take_group_requests();
        let file = run.page.take_lookup();
        if let Some(file) = file
            && let Some(index) = self.lookup.index()
            && let Ok(position) = index.at_entry_file(&file)
        {
            self.to_lookup(|lookup| lookup.open_position(position));
        }
        if sign_in {
            self.open_sign_in();
        }
        if packages {
            self.open_campaign(CampaignTab::Packages);
        }
        if let (Some(path), Some(campaign)) = (group, active) {
            let _ = self.encounters.open_group_in_plan(&path, campaign);
            self.page = Page::Encounters;
        }
        if let Some(name) = new_group {
            self.encounters.new_group_from_run(&name);
            self.page = Page::Encounters;
        }
    }

    /// The groups of the session's plan.
    fn route_plan(&mut self, active: Option<&persistence::Campaign>) {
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
            // The same value blocks the button, so a refusal needs no words.
            let _ = self.encounters.new_group_in_plan();
        }
        if let Some(path) = self.sessions.wants_group.take()
            && let Some(campaign) = active
        {
            match self.encounters.open_group_in_plan(&path, campaign) {
                encounters::PlanOpen::Opened => {}
                encounters::PlanOpen::Refused(_) => {
                    let group = self.encounters.plan_group_id(&path);
                    let session = self.sessions.selected_id();
                    self.sessions.plan_group_refused = group.map(|id| (session, id));
                }
                encounters::PlanOpen::Failed => self.page = Page::Encounters,
            }
        }
        // Another session, or nothing unsaved any more, ends the refusal.
        let refused = self.sessions.plan_group_refused;
        let stands = refused.is_some_and(|(session, group)| {
            session == self.sessions.selected_id() && self.encounters.plan_refusal_stands(group)
        });
        if !stands {
            self.sessions.plan_group_refused = None;
            self.encounters.forget_plan_refusal();
        }
    }

    /// A fight that the plan or a DM screen tile opens. Where it was asked for, a refusal shows.
    fn route_fight(&mut self, campaign: &persistence::Campaign, on_screen: bool) {
        use encounters::ListAction;
        if std::mem::take(&mut self.sessions.wants_runs_refresh) {
            self.encounters.read_runs_again(campaign);
        }
        let mut asked = false;
        if let Some(path) = self.sessions.wants_fight.take() {
            self.encounters
                .run_path(&path, campaign, self.campaigns.modules());
            asked = true;
        }
        if let Some(path) = self.sessions.wants_saved_run.take() {
            self.encounters.open_saved_run(&path, campaign);
            asked = true;
        }
        let resume = self.sessions.wants_resume.take().map(ListAction::Resume);
        let again = self.sessions.wants_continue.take();
        for act in resume
            .into_iter()
            .chain(again.map(ListAction::ContinueFight))
        {
            self.encounters.list_act(act, campaign, &self.campaigns);
            asked = true;
        }
        if let Some(fight) = self.sessions.wants_start_fight.take() {
            self.start_fight_with(&fight);
        }
        if let Some(log) = self.sessions.wants_log.take() {
            self.open_in_lookup(log.entry);
            let note = (campaign.id, log.entry);
            let reader = &mut self.lookup.reader;
            reader.open_scene_log(note, &log.name, &log.words, log.session);
        }
        let started = self.encounters.go_to_run.is_some();
        let on_plan = !on_screen && self.page == Page::Sessions;
        if !asked || started && !on_plan {
            return;
        }
        if on_screen {
            let words = self.encounters.take_refusal();
            let words = words.unwrap_or_else(|| "The fight did not start.".to_owned());
            self.screen.acts.refuse(words);
            return;
        }
        let why = match on_plan && !started {
            true => self.encounters.take_refusal(),
            false => None,
        };
        if !started && why.is_none() {
            self.page = Page::Encounters;
        }
        if on_plan {
            self.sessions.plan_fight_answer(why);
        }
    }

    fn route_sessions(&mut self, active: Option<&persistence::Campaign>, ctx: &StateContext) {
        use std::mem::take;
        let sessions = &mut self.sessions;
        let selected = sessions.selected_id();
        if take(&mut sessions.wants_encounters) {
            self.page = Page::Encounters;
        }
        if take(&mut sessions.wants_new_fight) {
            // Encounters shows the draft that refuses it.
            let _ = self.encounters.new_from_plan(selected);
            self.page = Page::Encounters;
        }
        if let Some(id) = sessions.wants_edit_encounter.take()
            && let Some(campaign) = active
        {
            match self.encounters.edit_from_plan(id, selected, campaign) {
                Ok(()) => self.page = Page::Encounters,
                Err(why) => sessions.encounter_not_opened(why),
            }
        }
        if take(&mut sessions.wants_back_to_run) | take(&mut self.timeline_page.wants_back_to_run) {
            self.page = Page::Run;
        }
        let refresh = take(&mut sessions.wants_content_refresh);
        let written = sessions.take_index_change();
        let link = take(&mut sessions.wants_campaign_link);
        let entry = sessions.wants_lookup_id.take();
        let to = sessions.wants_destination.take();
        if link {
            self.open_campaign(CampaignTab::Link);
        }
        if let Some(id) = self.campaign_content.open_lookup.take() {
            self.lookup.open_id(id);
        }
        if refresh {
            self.read_files_again();
        }
        if written != lookup::Changed::Nothing {
            self.lookup.files_written(written);
            ctx.request_repaint();
        }
        if let Some(id) = entry {
            self.open_in_lookup(id);
        }
        if let Some(to) = to {
            self.to_lookup(|lookup| lookup.open_destination(&to));
        }
    }

    /// What Lookup opens on a page.
    fn route_lookup(&mut self) {
        match self.lookup.open_written.take() {
            Some((lookup::WrittenIn::Session(id), excerpt)) => {
                self.sessions.open(id);
                match excerpt {
                    Some(excerpt) => self.sessions.gv_show_excerpt(id, &excerpt),
                    None => self.sessions.gv_show_match(id, self.lookup.query()),
                }
                self.page = Page::Sessions;
            }
            Some((lookup::WrittenIn::Event(id), excerpt)) => {
                let (words, book) = (self.lookup.query(), &self.timeline);
                self.timeline_page
                    .open_written(&id, book, words, excerpt.as_ref());
                self.page = Page::Timeline;
            }
            None => {}
        }
        let Some(open) = self.lookup.open_in_library.take() else {
            return;
        };
        let campaign = self.campaigns.active_id();
        let note = open.entry.kind == "world" || open.entry.kind == world::NOTE_KIND;
        if let Some(campaign) = campaign.filter(|_| note) {
            self.world_page.reveal(campaign, open.entry.id);
            if let Some(target) = open.passage {
                self.world_page.open_passage(open.entry.id, Some(target));
            }
            self.lookup.close();
            self.page = Page::World;
        } else if !self.library.dirty() {
            self.page = Page::Library;
            self.library
                .read_from_lookup(Some(open.file), &open.entry, campaign, open.find);
            self.lookup.close();
        }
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
        if ctx.take(requests::ENCOUNTER_IDENTITY_CHANGED).is_some() {
            self.read_files_again();
        }
        let activated = ctx.take(requests::WINDOW_ACTIVATED).is_some();
        if activated {
            self.check_files();
        }
        let open = self.campaigns.active_campaign();
        let root = open.as_ref().map(|campaign| &*campaign.path);
        self.screen
            .follow(root, self.page == Page::Screen, activated, ctx);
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
                self.library
                    .refresh_destination(&root, ctx, &self.campaigns);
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
        self.library
            .note_campaign(open.as_ref().map(|campaign| campaign.id));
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
        self.encounters.clear_notice();
        self.sessions.clear_notice();
        self.world_page.reader.clear_notice();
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
