//! The app's state and its frame logic. `gui` draws it.
use crate::state_context::StateContext;
pub use splat_character::{character, memo};
pub use splat_content::{content, dice};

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
#[cfg(test)]
mod fixtures;
mod gui;
mod places;
mod recovery;
mod rests;
mod text_size;
mod touchpad;
mod trackers {
    pub(crate) mod form;
    pub use splat_trackers::trackers::*;
}
mod ui_state;
mod unsaved;
use character::stable_id;
use splat_campaign_packages::campaign_content;
use splat_canvas as canvas;
use splat_content_ui::{
    art, campaigns, content_workspace, copy_dialog, dndbeyond, hermetic, history, link_rename,
    lookup,
    lookup::card::Destination,
    markdown_view, matching, persistence, requests,
    requests::{Ask, EncounterRenamed},
    roll_table, rolls,
};
pub use splat_design::{design, state_context};
use splat_encounters_ui::{
    encounter_run, encounter_settings::CombatFolder, encounters, encounters::EncounterSection,
};
use splat_library_page::library;
use splat_party::party;
use splat_screen::screen;
#[cfg(test)]
use splat_services::credentials;
use splat_services::{processing, settings};
use splat_sessions_ui::{sessions, sessions::NewName, sessions::page::PlanAct, timeline};
use unsaved::SettingsForm;
#[cfg(test)]
use {
    splat_content_ui::{sheet_writer, test_support},
    splat_encounters_ui::encounter_settings,
    splat_party::combat_sync,
    splat_services::recording,
};
mod world {
    pub use splat_content_ui::world::*;
    pub use splat_world_page::page;
}
pub use gui::gallery::run as run_gallery;

use std::path::Path;
use std::sync::Arc;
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

/// One place at a time can take the Notes panel's space or its words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NotesCover {
    Lookup,
    Log,
}

struct Splat {
    page: Page,
    campaign_tabs: std::collections::HashMap<Uuid, CampaignTab>,
    settings_tab: SettingsTab,
    encounter_section: EncounterSection,
    encounter_search_origin: Option<EncounterSection>,
    /// A chosen sheet takes priority over inventory when only one fits.
    party_sheet_requested: bool,
    touchpad_speed: touchpad::TouchpadSpeed,
    text_size: text_size::TextSize,
    less_motion: bool,
    shown_page: Page,
    /// The page of an open form, and the page where the DM asked for it.
    form_from: Option<(Page, Page)>,
    rolled: Option<(Option<Uuid>, Arc<rolls::NumberPreview>)>,
    notes_cover: Option<NotesCover>,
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
    tracker_forms: trackers::form::Forms,
    sessions: sessions::page::Sessions,
    timeline: timeline::Book,
    timeline_page: timeline::page::TimelinePage,
    world_notes: world::texts::Texts,
    world_page: world::page::WorldPage,
    processing: processing::settings::ProcessingSettings,
    /// Where Close fight goes.
    run_origin: Page,
    carry_key: Option<CarryKey>,
    /// A rest waits, from the last `update_carry`.
    rest_waits: bool,
    art: art::Loader,
    ui_store: ui_state::Store,
    recovery: recovery::Recovery,
    screen: screen::DmScreen,
    screen_kept: screen::Kept,
}

/// The session and the start of play, the play of the sessions while a rest waits, the Timeline, an
/// open fight, the saved runs, whether their folder is known, and the numbers of the party.
type CarryKey = (
    (Option<Uuid>, Option<Uuid>),
    Option<(design::memo::Revision, design::memo::Revision)>,
    design::memo::Revision,
    bool,
    design::memo::Revision,
    bool,
    Option<Uuid>,
    (design::memo::Revision, design::memo::Revision),
);

impl library::Desk for Splat {
    fn library(&mut self) -> (&mut library::Library, &mut campaigns::Campaigns) {
        (&mut self.library, &mut self.campaigns)
    }

    fn library_is_open(&self) -> bool {
        self.page == Page::Library
    }

    fn draft_uses(
        &self,
        creatures: &[Uuid],
        restored: &std::collections::HashSet<&std::path::Path>,
    ) -> Option<String> {
        self.encounters.draft_uses_except(creatures, restored)
    }
}

impl Default for Splat {
    fn default() -> Self {
        let world_notes = world::texts::Texts::default();
        Self {
            page: Default::default(),
            campaign_tabs: Default::default(),
            settings_tab: Default::default(),
            encounter_section: Default::default(),
            encounter_search_origin: None,
            party_sheet_requested: false,
            touchpad_speed: touchpad::TouchpadSpeed::default(),
            text_size: Default::default(),
            less_motion: false,
            shown_page: Default::default(),
            form_from: None,
            rolled: None,
            notes_cover: None,
            close_state: CloseState::Open,
            file_writes: Default::default(),
            library: library::Library::with_world_notes(&world_notes),
            campaign_content: Default::default(),
            copy_dialog: None,
            copy_drafts: Default::default(),
            settings: Default::default(),
            campaigns: campaigns::Campaigns::user(),
            dndbeyond: Default::default(),
            party: Default::default(),
            roll_session: sessions::page::Played::No,
            rests: Default::default(),
            encounters: encounters::Encounters::with_world_notes(&world_notes),
            lookup: lookup::Lookup::with_world_notes(&world_notes),
            trackers: trackers::Trackers::with_ids(hermetic::new_uuid),
            tracker_forms: Default::default(),
            sessions: Default::default(),
            timeline: Default::default(),
            timeline_page: Default::default(),
            world_page: world::page::WorldPage::with_world_notes(&world_notes),
            world_notes,
            processing: Default::default(),
            run_origin: Page::Encounters,
            carry_key: None,
            rest_waits: false,
            art: Default::default(),
            ui_store: ui_state::Store::user(),
            recovery: Default::default(),
            screen: Default::default(),
            screen_kept: Default::default(),
        }
    }
}

#[derive(
    Clone, Copy, Default, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize,
)]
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

/// A wait for Apply holds the losses that the DM accepted. It ends in a fresh check of them.
#[derive(Default, PartialEq)]
enum CloseState {
    #[default]
    Open,
    /// The files that a partial Save and close saved.
    Prompt(Vec<String>),
    AfterApply(Vec<unsaved::Work>),
    /// After Save and close: the password manager takes a key. What the DM asked to save.
    AfterKeys(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash, serde::Serialize, serde::Deserialize)]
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

fn fight_refusal(why: Option<String>) -> String {
    why.unwrap_or_else(|| "The fight did not start.".to_owned())
}

impl Splat {
    /// The window's own dialogs take the keyboard before the page or side panels.
    fn window_dialog_open(&self) -> bool {
        self.copy_dialog.is_some() || self.close_state != CloseState::Open
    }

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

    fn restore(&mut self) -> ui_state::UiState {
        let saved = self.ui_store.load();
        let active = self.campaigns.active_campaign();
        self.recovery.open(&self.ui_store, active.as_ref());
        self.touchpad_speed = saved.touchpad_speed;
        self.text_size = saved.text_size;
        self.less_motion = saved.less_motion;
        self.sessions.play.places.clone_from(&saved.session_places);
        self.sessions.play.ended.clone_from(&saved.ended_sessions);
        self.sessions.party_bar = saved.party_bar;
        self.party.sync_off.clone_from(&saved.party_sync_off);
        self.party.own.clone_from(&saved.party_hp);
        self.party.restore_current(saved.party_member.clone());
        self.sessions.notebooks.clone_from(&saved.notebooks);
        self.world_page.restore(saved.world_places.clone());
        self.screen_kept = saved.dm_screen.clone();
        self.lookup.restore_recent(&saved.lookup_recent);
        self.page = saved
            .page
            .as_deref()
            .and_then(Page::from_name)
            .unwrap_or_default();
        if let (Some(open), Some(active)) = (&saved.open_run, &active)
            && open.campaign == active.id
        {
            self.encounters
                .restore_owned_run(&open.path, open.owner.0, active);
            if !self.encounters.has_run() {
                self.page = Page::Encounters;
            } else if let Some(run) = self.running_fight() {
                self.sessions.restore_run(run, open.owner);
            } else if let Some(run) = self.encounters.run_mut()
                && run.id() == open.owner.0
                && matches!(run.state().phase, encounter_run::Phase::Setup)
            {
                run.page.setup_session = open.owner.1;
            }
        }
        saved
    }

    fn ui_state_now(
        &self,
        column_widths: std::collections::BTreeMap<String, f32>,
        window: Option<ui_state::WindowPlace>,
        last_places: std::collections::BTreeMap<Uuid, places::Item>,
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
            window,
            last_places,
            touchpad_speed: self.touchpad_speed,
            text_size: self.text_size,
            less_motion: self.less_motion,
            party_bar: self.sessions.party_bar,
            party_sync_off: self.party.sync_off.clone(),
            party_hp: self.party.own.clone(),
            party_member: self.party.current_members().clone(),
            notebooks: self.sessions.notebooks.clone(),
            world_places: self.world_page.left(),
            dm_screen: self.screen_kept.clone(),
            lookup_recent: self.lookup.recent_to_keep(),
            page: Some(page.name().to_owned()),
            session_places: self.sessions.play.places.clone(),
            ended_sessions: self.sessions.play.ended.clone(),
            open_run: run.and_then(|run| {
                Some(ui_state::OpenRun {
                    campaign: self.campaigns.active_id()?,
                    path: run.path()?.to_path_buf(),
                    owner: (
                        run.id(),
                        match run.state().phase {
                            encounter_run::Phase::Setup => run.page.setup_session,
                            _ => self.sessions.run_destination(),
                        },
                    ),
                })
            }),
        }
    }

    fn road_fight(encounters: &mut encounters::Encounters) -> sessions::page::RoadFight {
        sessions::page::RoadFight {
            source: encounters.run().map(|run| run.source),
            targets: encounters.plan_kept().names,
            runs: encounters.saved_runs(),
        }
    }

    fn setup_day(&mut self, session: Uuid) -> Option<&str> {
        let encounters = &mut self.encounters;
        let files = [
            encounters.plan_fights_revision(),
            encounters.saved_runs_revision(),
        ];
        self.sessions.setup_day(session, &self.timeline, files, || {
            Self::road_fight(encounters)
        })
    }

    pub(crate) fn begin_round_one(&mut self, session: Option<Uuid>) {
        let fight = Self::road_fight(&mut self.encounters);
        let place = self
            .sessions
            .first_free_at_start(&mut self.timeline, session, &fight);
        if let Some(run) = self.encounters.run_mut() {
            run.begin_on(place);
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
        let (session, fight) = (
            self.sessions.current(),
            Self::road_fight(&mut self.encounters),
        );
        let road = self
            .sessions
            .road_at_begin(&mut self.timeline, session, &fight)?;
        road.inspect_err(|why| self.tell_run(why)).ok()
    }

    fn confirm_road(&mut self, fact: &timeline::RunFact, mark: &timeline::checks::RoadMark) {
        let (session, fight) = (
            self.sessions.current(),
            Self::road_fight(&mut self.encounters),
        );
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

    /// Starting HP for the session in play or the session chosen in Setup.
    fn update_carry(&mut self, session: Option<Uuid>) {
        let active = self.campaigns.active_campaign();
        let directory = active
            .as_ref()
            .and_then(|campaign| self.encounters.run_directory(campaign));
        let key = (
            (session, self.sessions.play.started),
            self.rest_waits.then(|| self.sessions.play_facts()),
            self.timeline.revision(),
            self.timeline.open_fight.is_some(),
            self.encounters.saved_runs_revision(),
            directory.is_some(),
            self.campaigns.active_id(),
            self.party.numbers(),
        );
        if self.carry_key.as_ref() == Some(&key) {
            return;
        }
        self.carry_key = Some(key);
        let waits_in: Vec<_> = self.timeline.waiting_sessions().collect();
        self.rest_waits = !waits_in.is_empty();
        let active_id = self.campaigns.active_id();
        let remembered = active_id.map(|campaign| self.party.remembered_order(campaign));
        let remembered = remembered.unwrap_or(0);
        let remembered = remembered.max(self.encounters.remembered_order());
        self.timeline.remembered_order = remembered;
        let (sessions, book) = (&mut self.sessions, &mut self.timeline);
        let plays = sessions.play.started.or(sessions.in_play());
        let plays = plays.map(|id| sessions.ordered_by(&waits_in, id, book));
        let plays = plays.unwrap_or_default();
        if (sessions.play.started.is_some() || !plays.is_empty()) && book.play(&plays) {
            sessions.play.started = None;
        }
        let with_page = session.map(|id| sessions.ordered_by(&waits_in, id, book));
        let over = sessions.sessions_over(&waits_in, book);
        let plays = (over, with_page.unwrap_or_default());
        let saved = |run| self.encounters.saved_party(run);
        let story = book.play_story(session, plays, stable_id, saved);
        self.encounters.carry.set(self.party.set_story(story));
    }

    fn setup_read(&self) -> bool {
        self.timeline.unreadable().is_none()
            && self.party.is_read(self.campaigns.active_id())
            && self.encounters.is_read()
    }

    /// Only while asking where to start this setup. Neither choice orders a rest yet.
    fn setup_difference(&self, choices: [Uuid; 2]) -> Option<[String; 2]> {
        let run = self.encounters.run()?;
        if self.page != Page::Run
            || run.state().phase != encounter_run::Phase::Setup
            || !self.setup_read()
        {
            return None;
        }
        let waiting = self.timeline.waiting_sessions().collect::<Vec<_>>();
        let over = self.sessions.sessions_over(&waiting, &self.timeline);
        let choices = choices.map(|id| {
            let ordered = self.sessions.ordered_by(&waiting, id, &self.timeline);
            let saved = |run| self.encounters.saved_party(run);
            let story = self
                .timeline
                .story_for(Some(id), (&over, &ordered), stable_id, saved);
            self.party.preview_carry(story)
        });
        run.setup_difference(&choices)
    }

    /// The setup in the window has the HP that Party shows. While a file is not read, Party can
    /// show an older number for a moment.
    fn update_setup(&mut self) {
        let session = self.carry_key.as_ref().and_then(|key| key.0.0);
        let known = session.is_some() || self.sessions.live_place().is_none();
        if known && self.setup_read() {
            self.encounters.follow_party();
        }
    }

    /// The page, unless it waits for a campaign.
    fn content_page(&self) -> Option<Page> {
        (!self.page.needs_campaign() || self.campaigns.active_id().is_some()).then_some(self.page)
    }

    fn blocked_switch(&self) -> Option<&'static str> {
        if self
            .recovery
            .campaign
            .as_ref()
            .is_some_and(recovery::File::at_risk)
        {
            return Some(unsaved::NOT_COPIED);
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

    pub(crate) fn open_sign_in(&mut self) {
        self.open_tab(PageTab::Settings(SettingsTab::Account));
        self.settings.focus_sign_in();
    }

    fn readers(&mut self) -> [&mut world::Reader; 2] {
        [&mut self.world_page.reader, &mut self.lookup.reader]
    }

    /// What the readers show of the run, the session in play and the Timeline.
    fn follow_world(&mut self, ctx: &StateContext) {
        use world::files::{SavedCard, Went};
        for change in &self.world_page.files.went {
            match change {
                Went::Moved { from, to } => {
                    self.library.follow_moved(from.0, to.0, &to.1);
                    self.sessions.follow_moved([from, to].map(Clone::clone));
                }
                Went::Gone(id, Some(SavedCard::Scene(scene))) => {
                    self.sessions.undo_scene_link(*id, scene)
                }
                Went::Gone(..) => {}
            }
        }
        self.world_page.follow_files(&mut self.lookup);
        let mut refresh = std::mem::take(&mut self.world_page.reload);
        // A file command can rewrite links or discover an outside edit
        // when it refuses. Library and Lookup need the same paths.
        refresh.add(std::mem::take(&mut self.world_page.files.reload));
        for reader in self.readers() {
            refresh.add(std::mem::take(&mut reader.reload));
        }
        let texts = &self.world_notes;
        refresh.add(texts.poll(std::time::Instant::now()));
        self.library.follow_world(&self.campaigns, &refresh);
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
        let last_session = self.sessions.last_link(&self.timeline);
        let day = self.timeline.shape().day_now();
        let run = self.encounters.run();
        let sides = run.map(|run| run.side_names());
        let in_run = run.map(|run| run.arrivals_in_run()).unwrap_or_default();
        let run_owner = self.run_owner();
        for reader in self.readers() {
            reader.played.clone_from(&played);
            reader.played_id = played_id;
            reader.last_session.clone_from(&last_session);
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
            self.sessions.adopt_run_file(previous, run.id());
        }
        Some(result)
    }

    fn add_from_reader(
        &mut self,
        index: &lookup::ContentIndex,
        add: &world::AddToFight,
    ) -> Result<(), String> {
        let stat_block = &index.items[index.one_file(add.stat_block)?];
        let npc = if add.npc {
            Some(&index.items[index.one_file(add.entry)?].entry)
        } else {
            None
        };
        let Some(run) = self.encounters.run_mut() else {
            return Ok(());
        };
        run.add_entry_to_fight(
            std::sync::Arc::new(stat_block.entry.clone()),
            npc,
            stat_block.file_clue.as_deref().map(str::to_owned),
        )
    }

    fn make_house_rule_note(&mut self) -> Option<design::ResultOrder> {
        let campaign = self.campaigns.active_campaign()?;
        match self.encounters.make_house_rule_note(&campaign) {
            Ok(()) => {
                self.read_files_again();
                Some(self.encounters.made_rule()?.id)
            }
            Err(error) => {
                self.encounters.say_settings_error(error);
                self.open_campaign(CampaignTab::RunSettings);
                None
            }
        }
    }

    fn show_form_on(&mut self, page: Page) {
        let from = std::mem::replace(&mut self.page, page);
        self.form_from = (from != page).then_some((page, from));
    }

    /// The way back ends with the form, or when the DM goes to another page.
    fn follow_form(&mut self) {
        let open = match self.page {
            Page::Sessions => self.sessions.gv_form_open() && !self.sessions.gv_editing_details(),
            Page::Library => self.library.form == library::Form::Packages,
            _ => false,
        };
        self.form_from = self
            .form_from
            .filter(|(page, _)| open && *page == self.page);
    }

    /// Reads every file again, as **Reload from disk** in Settings asks. Drafts stay. The list of
    /// campaigns can change the open one, so Splat reads it only with `list`: nothing holds that
    /// campaign.
    fn reload_from_disk(&mut self, list: bool) {
        if list {
            self.campaigns.reload_from_disk();
        }
        // A file can come back between scans without changing the list of saved fights.
        self.sessions.forget_fight();
        self.check_files();
        self.read_files_again();
    }

    fn read_files_again(&mut self) {
        self.lookup.refresh();
        self.lookup.files_changed = true;
    }

    /// Everything that reads the content folder `root` reads it again.
    fn folder_changed(&mut self, root: &Path) {
        self.library.refresh_destination(root);
        self.campaign_content.refresh_destination();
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

    fn add_tracker_act_to_timeline(&mut self) -> Option<design::ResultOrder> {
        let made = self.trackers.event_to_add()?;
        let event = self.timeline.add(timeline::Kind::Event, made.session);
        self.timeline.edit_event(&event, |added| {
            added.title.clone_from(&made.title);
            added.notes = made.words();
        });
        let runs = self.encounters.saved_runs();
        let ticket = self
            .timeline
            .record_added(&event, Some("the Timeline"), &runs)?;
        self.trackers.event_added(made, event.clone(), ticket);
        self.timeline.acts.offer("Show event", move |book| {
            book.asks.push(Ask::Event(event.clone()));
        });
        Some(ticket)
    }

    fn search_lookup(&mut self) {
        self.in_lookup(lookup::Lookup::take_keyboard);
    }

    fn in_lookup<T>(&mut self, show: impl FnOnce(&mut lookup::Lookup) -> T) {
        self.notes_give_way();
        show(&mut self.lookup);
    }

    pub(crate) fn open_in_lookup(&mut self, id: Uuid) {
        self.in_lookup(|lookup| lookup.open_id(id));
    }

    /// The path comes before the id: two packages can hold one id.
    pub(crate) fn open_library_file(&mut self, file: &lookup::EntryFile) {
        if let Err(reason) = self.open_entry_file(file) {
            self.library.acts.refuse(reason);
        }
    }

    pub(crate) fn open_entry_file(&mut self, file: &lookup::EntryFile) -> Result<(), String> {
        let wait = || format!("Wait for Lookup to load before opening {}.", file.path);
        let index = self.lookup.index().ok_or_else(wait)?;
        let at = index.at_entry_file(file)?;
        self.in_lookup(|lookup| lookup.open_position(at));
        Ok(())
    }

    fn notes_waiting(&self) -> bool {
        self.notes_cover == Some(NotesCover::Lookup)
    }

    fn notes_give_way(&mut self) {
        self.cover_notes(NotesCover::Lookup, true);
    }

    fn cover_notes(&mut self, by: NotesCover, present: bool) {
        // A live log can take over from Lookup. Lookup cannot take the words from the log.
        if present && (self.sessions.notes_open || self.notes_waiting()) {
            self.sessions.notes_open = false;
            self.notes_cover = Some(by);
        } else if !present && self.notes_cover == Some(by) {
            self.notes_cover = None;
            match by {
                NotesCover::Lookup => self.sessions.notes_come_back(false),
                NotesCover::Log => {
                    self.sessions.notes_open = self.sessions.explicit_play().is_some()
                }
            }
        }
    }

    fn close_notes(&mut self) {
        self.sessions.notes_open = false;
        self.notes_cover = None;
    }

    fn close_panels(&mut self) {
        self.lookup.close();
        self.close_notes();
    }

    fn toggle_notes(&mut self) {
        let waiting = self.notes_cover.take() == Some(NotesCover::Lookup);
        let on_page = self.page == Page::Sessions;
        if !on_page {
            self.lookup.close();
            if waiting {
                self.sessions.notes_come_back(true);
                return;
            }
        }
        self.sessions.toggle_notes(on_page);
    }

    /// Before the Run page draws. False when there is no run.
    pub(crate) fn run_page_begin(&mut self, compact: bool) -> bool {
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
            run.account_status = Some(self.settings.status());
            run.recording_notice = self.sessions.run_notice();
            let notes = self.sessions.notes_open;
            let panel = self.lookup.place() == lookup::Place::Panel || notes;
            let notes = match (notes, self.sessions.gv_panel_takes_words()) {
                (false, _) => encounter_run::NotesBeside::Closed,
                (true, false) => encounter_run::NotesBeside::NoNote,
                (true, true) => encounter_run::NotesBeside::TakesWords,
            };
            run.page.beside(panel, notes, compact);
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
            self.sessions
                .after_a_step_back_to_note(self.notes_waiting());
        }
    }

    /// The last roll outside a fight, until the next one or another page.
    fn number_preview(&self) -> Option<&Arc<rolls::NumberPreview>> {
        Some(&self.rolled.as_ref()?.1)
    }

    /// A participant's own numbers use the run's dice and Log. Other rolls are previews.
    fn route_rolls(&mut self, ctx: &StateContext) {
        let campaign = self.campaigns.active_id();
        let hidden = rolls::take_hidden(ctx);
        self.rolled.take_if(|(id, _)| hidden || *id != campaign);
        let mut run = self.encounters.run_mut().filter(|_| self.page == Page::Run);
        if let Some((caster, spell)) = rolls::take_cast(ctx)
            && let Some(run) = &mut run
        {
            run.concentrate_on(caster, &spell);
        }
        let Some(ask) = rolls::take_ask(ctx, campaign) else {
            return;
        };
        self.rolled = match run.filter(|_| ask.roller.is_some()) {
            Some(run) => {
                run.roll_link(ask);
                None
            }
            None => rolls::preview(ctx, &ask).map(|roll| (campaign, Arc::new(roll))),
        };
    }

    /// Each way to the copy dialog: an entry, and a copy that waits.
    pub(crate) fn show_copy_dialog(&mut self, dialog: Option<copy_dialog::CopyDialog>) {
        self.library.copy_opened();
        self.copy_dialog = dialog;
    }

    /// Make the copy of the open dialog. A dialog that cannot make it stays open with the reason.
    pub(crate) fn make_copy(&mut self) {
        let dialog = self.copy_dialog.as_mut();
        let Some(copied) = dialog.and_then(|dialog| dialog.create(&self.campaigns)) else {
            return;
        };
        let root = copied.root.clone();
        self.copy_dialog = None;
        self.library.copy_made(copied, self.campaigns.active_id());
        self.page = Page::Library;
        self.folder_changed(&root);
    }

    /// Close the copy dialog. Changed fields wait for the next copy of the entry.
    pub(crate) fn close_copy_dialog(&mut self) {
        let Some(dialog) = self.copy_dialog.take() else {
            return;
        };
        if dialog.changed() {
            self.library.copy_kept(&dialog.source.entry.name);
        }
        self.copy_drafts.pause(&dialog);
    }

    pub fn begin_draw(&mut self) {
        let written = self.file_writes.changed();
        let campaign = self.campaigns.active_campaign();
        let (campaign, index) = (campaign.as_ref(), self.lookup.index());
        for reader in [&mut self.world_page.reader, &mut self.lookup.reader] {
            reader.follow_index(campaign, index.as_ref(), written);
        }
        self.world_page
            .files
            .follow(campaign, index.as_ref(), written);
        self.world_notes.begin_draw();
    }

    fn around_library(&self) -> library::SeenAround {
        library::SeenAround {
            on_page: self.page == Page::Library,
            campaign: self.campaigns.active_id(),
            in_lookup: self.lookup.current_id().filter(|_| self.lookup.open),
        }
    }

    pub(crate) fn keep_library_enter(&mut self) -> bool {
        self.library.keep_enter(self.around_library())
    }

    /// Another file has the id of the entry: in the Library, or in Lookup, which reads the files at
    /// other times.
    pub(crate) fn shares_library_id(&self, at: usize) -> bool {
        let library = &self.library;
        let twins = library.loaded.as_ref().map(|all| all.duplicates(at));
        let in_lookup = library.note_file(at).zip(self.lookup.index());
        twins.is_some_and(|twins| !twins.is_empty())
            || in_lookup.is_some_and(|(own, index)| {
                let mut files = index.files_with_id(own.id).iter();
                files.any(|&file| index.entry_file(file).as_ref() != Some(&own))
            })
    }

    /// A press on a row of the Library. A note with a page of its own opens there. It opens in the
    /// Library beside a draft, while another file has its id, and when its page does not have it.
    pub(crate) fn press_library_entry(&mut self, at: usize) -> bool {
        let library = &self.library;
        let note = library.loaded.as_ref().map(|loaded| &loaded.notes[at]);
        let paged = note.filter(|note| {
            note.has_own_page() && !library.draft_stays() && !self.shares_library_id(at)
        });
        let entry = paged.and_then(|note| note.entry.as_ref());
        match entry.map(|entry| (entry.id, entry.kind == "world")) {
            Some((id, true)) => self.show_in_world(id),
            Some((id, false)) if self.edit_encounter(id, None).is_ok() => {}
            _ => return self.library.press(at),
        }
        true
    }

    /// Does what the parts of the app asked of each other since the last frame.
    fn route(&mut self, ctx: &StateContext) {
        use std::mem::take;
        if let Some(at) = self.library.follow_enter(self.around_library()) {
            self.library.entered = self.press_library_entry(at);
        }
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
        let asks = asks.map(take).into_iter().flatten();
        let run = self.encounters.run_mut();
        let run = run.map(|run| take(&mut run.page.asks));
        for ask in asks.chain(run.into_iter().flatten()) {
            let _ = self.answer(ask, ctx);
        }
        self.follow_world(ctx);
        self.follow_packages();
        match self.library.take_peek() {
            Some(library::Peek::Link(id)) => self.open_in_lookup(id),
            Some(library::Peek::File(file)) => self.open_library_file(&file),
            None => {}
        }
        let mut written = self.sessions.take_index_change();
        let characters = self.party.by_hand.take_changed();
        if let Some(campaign) = self.campaigns.active_id() {
            self.lookup.files_changed |= !characters.is_empty();
            for path in characters {
                written.add(lookup::Changed::note(campaign, &path));
            }
        }
        if let Some(index) = self.lookup.index() {
            // The first copy of a member's sheet is a new note.
            let copied = std::mem::take(&mut self.party.reader.copied);
            if copied.iter().any(|note| index.position(*note).is_none()) {
                self.lookup.check_files();
                ctx.request_repaint();
            }
        }
        if written != lookup::Changed::Nothing {
            self.lookup.files_written(written);
            ctx.request_repaint();
        }
        if self.page == Page::Encounters {
            if !self.encounters.editor_open() {
                self.reveal_encounter();
            }
        } else {
            self.encounters.end_session_route();
        }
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
            Ask::Open(Destination::Canvas(name)) => {
                self.world_page.open_canvas(name);
                self.page = Page::World;
            }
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
            Ask::FullHp(rest) => self.sessions.count_rest(&mut self.timeline, &rest, true),
            Ask::BackToSession(id, file) => {
                self.sessions.select(Some(id));
                self.sessions.plan_view().reveal = file.map(sessions::page::Reveal::File);
                self.page = Page::Sessions;
            }
            Ask::BackToFight(line) => {
                self.open_session(line.session);
                self.sessions.return_to_fight(line);
            }
            Ask::SessionsPage => self.page = Page::Sessions,
            Ask::SessionForm => self.show_form_on(Page::Sessions),
            Ask::Encounters => self.page = Page::Encounters,
            Ask::NewEncounter => {
                self.page = Page::Encounters;
                if self.encounters.new_blocked().is_none() {
                    self.encounters.new_encounter();
                }
            }
            Ask::Rule(id) => {
                if let Some(campaign) = active {
                    self.library.refresh_destination(&campaign.path);
                    self.library.edit_copy(id, Some(campaign.id));
                    self.page = Page::Library;
                }
            }
            Ask::Arrival(at) => {
                if let Some(run) = self.encounters.run_mut() {
                    run.select_arrival(at);
                    self.page = Page::Run;
                }
            }
            Ask::AddToFight(add) => {
                if let Some(index) = self.lookup.index()
                    && let Err(why) = self.add_from_reader(&index, &add)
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
                    reader.open_log(note, &log.name, &log.words, Some(log.session));
                }
            }
            Ask::Evening(evening) => {
                let index = self.lookup.index();
                let (book, index) = (&self.timeline, index.as_deref());
                self.sessions.take_evening(&evening, book, index);
            }
            Ask::PlanLink(session, link) => {
                if self.sessions.gv_selected() == Some(session) {
                    self.sessions.add_saved_to_plan(link);
                } else {
                    let why =
                        "Saved, but not in the plan: its session is not open. Add it from there.";
                    self.encounters.acts.refuse(why);
                }
            }
            Ask::GroupRenamed(old, new) => self.sessions.rename_links(&old, &new),
            Ask::EncounterRenamed(EncounterRenamed {
                id,
                file,
                old,
                moves,
            }) => {
                let moved = moves.and_then(|moves| match moves {
                    true => self.sessions.move_links(&old, NewName::File(&file)),
                    false => Ok(()),
                });
                let acts = &mut self.encounters.acts;
                if let Err(why) = moved {
                    acts.refuse(why);
                }
                let index = self.lookup.index();
                let shown = index.map(|index| self.sessions.links_that_show(&index, &file, &old));
                let (words, list) = shown.unwrap_or_default();
                link_rename::kept_links(acts, format!("note:{id}"), words);
                if let Some(list) = list {
                    acts.offer("Copy file list", move |page| page.copy = Some(list.clone()));
                }
            }
            Ask::NpcMade(campaign, made) => {
                self.campaign_content.refresh_destination();
                if active
                    .as_ref()
                    .is_some_and(|open| open.place() == campaign.place())
                {
                    self.world_page
                        .open_from_library(&campaign, made, self.lookup.index_read());
                    self.page = Page::World;
                    // Check for outside changes after indexing the new note.
                    self.lookup.check_files();
                } else {
                    self.world_page.files.record(&campaign, made, None);
                    self.lookup.refresh();
                }
            }
            Ask::Copy(source) => {
                let dialog = self.copy_drafts.open(source, &self.campaigns, ctx);
                self.show_copy_dialog(Some(dialog));
            }
            // Sessions opens the Timeline with its folder in the same poll.
            Ask::Manifest => self.campaign_content.refresh_destination(),
            Ask::CampaignWritten => {
                // The encounters show the plans of the session notes.
                self.sessions.check_files();
                if let Some(campaign) = active {
                    self.folder_changed(&campaign.path);
                }
            }
            Ask::ReadFiles => self.read_files_again(),
            Ask::ContinueRun => {
                self.continue_run();
                ctx.request_repaint();
            }
            Ask::File(file) => return self.open_entry_file(&file),
            Ask::Packages => self.open_campaign(CampaignTab::Packages),
            Ask::RunGroup(path) => {
                if let Some(campaign) = active {
                    let open = encounters::ListAction::OpenGroup(path);
                    self.encounters.list_act(open, &campaign);
                    self.page = Page::Encounters;
                }
            }
            Ask::ReadRuns => {
                let exchanged = self
                    .sessions
                    .answer_run_undo(|target, held| self.encounters.exchange_run(target, held));
                if !exchanged && let Some(campaign) = active {
                    self.encounters.read_runs_again(&campaign);
                }
            }
        }
        Ok(())
    }

    fn show_event(&mut self, id: &str) {
        self.timeline_page.reveal(id, &mut self.timeline);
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
    /// An encounter or a group.
    fn edit_encounter(&mut self, id: Uuid, from: Option<Uuid>) -> Result<(), String> {
        if self.campaigns.active_id().is_some() {
            self.encounters.edit_from_plan(id, from)?;
            self.page = Page::Encounters;
        }
        Ok(())
    }

    fn edit_run_encounter(&mut self, id: Uuid) {
        let refusal = self.edit_encounter(id, None).err();
        if let Some(run) = self.encounters.run_mut() {
            run.error = refusal;
        }
    }

    fn edit_run_folder(&mut self) {
        self.open_campaign(CampaignTab::Link);
        self.encounters.run_folder_focus = true;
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

    fn repair(&mut self, repair: requests::LibraryRepair) {
        self.library.repair_file_link(repair);
        self.page = Page::Library;
    }

    fn repair_in_world(&mut self, path: &str) {
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.world_page.press_repair(&campaign, path);
            self.lookup.close();
            self.page = Page::World;
        }
    }

    fn show_generated(&mut self) {
        if self.world_page.held_npc().is_some() {
            if let Some(name) = self.lookup.generated().map(|npc| npc.name.as_str()) {
                self.world_page.refuse_lookup_npc(name);
            }
        } else if let Some(card) = self.lookup.take_generated() {
            self.world_page.show_generated(card);
        }
        self.lookup.close();
        self.page = Page::World;
    }

    fn open_written(
        &mut self,
        place: lookup::WrittenIn,
        excerpt: Option<&lookup::Excerpt>,
    ) -> bool {
        match place {
            lookup::WrittenIn::Session(id) => {
                self.open_session(id);
                if self.sessions.gv_selected() != Some(id)
                    || self.sessions.gv_selected_note().is_none()
                {
                    return false;
                }
                match excerpt {
                    Some(excerpt) => self.sessions.gv_show_excerpt(id, excerpt),
                    None => self.sessions.gv_show_match(id, self.lookup.query()),
                }
                true
            }
            lookup::WrittenIn::Event(id) => {
                let (words, book) = (self.lookup.query(), &mut self.timeline);
                self.timeline_page.open_written(&id, book, words, excerpt);
                self.page = Page::Timeline;
                self.timeline_page.selected.as_ref() == Some(&id)
            }
        }
    }

    fn open_from_lookup(&mut self, open: lookup::OpenEntry) -> bool {
        let campaign = self.campaigns.active_id();
        let note = open.entry.kind == "world" || open.entry.kind == world::NOTE_KIND;
        if campaign.is_some() && note {
            self.show_in_world(open.entry.id);
            if let Some(target) = open.passage {
                self.world_page.open_passage(open.entry.id, Some(target));
            }
        } else if !self.library.draft_stays() {
            self.page = Page::Library;
            self.library
                .read_from_lookup(open.file, &open.entry, campaign, open.find);
        } else {
            return false;
        }
        true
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

    fn take_run_action(&mut self, id: design::ResultOrder) -> Option<String> {
        self.encounters
            .take_run_action(id, &self.campaigns, &mut self.timeline)
    }

    pub(crate) fn continue_open_run(&mut self) {
        if self
            .encounters
            .open_continue_refusal(&self.campaigns)
            .is_none()
        {
            self.continue_run();
        }
    }

    fn continue_run(&mut self) {
        // The DM screen can open and continue the fight before the first poll.
        self.recover_fight_event();
        if let Some(run) = self.encounters.run_mut().filter(|run| run.ended()) {
            let ended = run.timeline_fact();
            run.unend(&mut self.timeline);
            if !run.ended() {
                self.timeline.open_fight = Some(ended);
            }
        }
    }

    pub(crate) fn new_run_group(&mut self, name: &str) {
        if let Some(run) = self.encounters.run_mut() {
            run.page.group_search = name.into();
        }
        self.encounters.new_group_from_run(name);
        self.page = Page::Encounters;
    }

    pub(crate) fn plan_act(&mut self, act: PlanAct) {
        use encounters::ListAction;
        let session = self.sessions.gv_selected();
        match act {
            PlanAct::StartFight(path) => self.act_on_fight(ListAction::Run(path)),
            PlanAct::StartPlanned(path, place) => {
                self.act_on_fight(ListAction::StartPlanned(path, place))
            }
            PlanAct::Resume(run, _) => self.act_on_fight(ListAction::Resume(run)),
            PlanAct::ContinueFight(run) => self.act_on_fight(ListAction::ContinueFight(run)),
            PlanAct::WholeRun(path) => {
                self.open_fight(|page, open| page.open_saved_run(&path, open))
            }
            PlanAct::NewFight => {
                self.encounters.new_from_plan(session);
                self.page = Page::Encounters;
            }
            PlanAct::NewGroup(name) => {
                self.encounters.new_group_from_plan(&name, session);
                self.page = Page::Encounters;
            }
            PlanAct::EditGroup(id) | PlanAct::EditEncounter(id) => {
                if let Err(why) = self.edit_encounter(id, session) {
                    self.sessions.acts.refuse(why);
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
        }
    }

    /// Makes an encounter with only a name, and adds it to the open plan.
    pub(crate) fn plan_new_fight(&mut self, name: &str) -> Result<(), String> {
        let link = self.encounters.make_named(name)?;
        let added = self.sessions.add_link_to_plan(&link);
        added.map_err(|why| format!("“{name}” is in Encounters, but not in the plan. {why}"))
    }

    fn act_on_fight(&mut self, act: encounters::ListAction) {
        self.open_fight(|page, open| page.list_act(act, open));
    }

    /// Opens a fight that the plan shows. The Session page says why it did not open.
    fn open_fight(
        &mut self,
        open: impl FnOnce(&mut encounters::Encounters, &persistence::Campaign),
    ) {
        match self.fight_opened(open) {
            Ok(()) => {}
            Err(Some(why)) => self.sessions.fight_not_opened(why),
            Err(None) => self.page = Page::Encounters,
        }
    }

    /// The DM screen reports its own refusals. A saved draft can open an editor instead.
    pub(crate) fn fight_on_screen(
        &mut self,
        open: impl FnOnce(&mut encounters::Encounters, &persistence::Campaign),
    ) -> Result<bool, String> {
        self.fight_opened(open).map_err(fight_refusal)?;
        self.opened_fight()
    }

    /// Continue fight takes the end away now, so that play starts only with a fight that goes on.
    pub(crate) fn opened_fight(&mut self) -> Result<bool, String> {
        if !self.encounters.take_continue() {
            return Ok(self.encounters.go_to_run.is_some());
        }
        self.continue_run();
        let Some(run) = self.encounters.run().filter(|run| run.ended()) else {
            return Ok(true);
        };
        let why = run.continue_blocked.map(str::to_owned);
        self.encounters.go_to_run = None;
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.close_shown_run(&campaign);
        }
        Err(fight_refusal(why))
    }

    /// `Err`: the fight did not open, with the reason where there is one.
    fn fight_opened(
        &mut self,
        open: impl FnOnce(&mut encounters::Encounters, &persistence::Campaign),
    ) -> Result<(), Option<String>> {
        let Some(campaign) = self.campaigns.active_campaign() else {
            return Ok(());
        };
        open(&mut self.encounters, &campaign);
        if self.encounters.go_to_run.is_some() {
            return Ok(());
        }
        let why = self.encounters.take_refusal();
        if why.is_none() && self.encounters.editor_open() {
            self.page = Page::Encounters;
            return Ok(());
        }
        Err(why)
    }

    /// Look at the campaign's files again at the next frame: another app can have written them.
    pub fn check_files(&mut self) {
        self.campaigns.check_names();
        self.lookup.check_files();
        self.sessions.check_files();
        if let Some(campaign) = self.campaigns.active_campaign() {
            self.encounters.read_runs_again(&campaign);
        }
        self.party.by_hand.reload();
    }

    fn poll_background(&mut self, ctx: &StateContext) {
        self.settings.poll(ctx);
        let epoch = self.settings.account_epoch();
        let login = self.settings.login();
        self.dndbeyond.poll(epoch, login, &mut self.campaigns);
        self.art.poll(ctx, self.campaigns.modules());
        let activated = ctx.take(requests::WINDOW_ACTIVATED).is_some();
        if activated {
            self.check_files();
        }
        self.campaigns.poll_names(ctx);
        let open = self.campaigns.active_campaign();
        let root = open.as_ref().map(|campaign| &*campaign.path);
        self.screen
            .follow(root, self.page == Page::Screen, activated, ctx);
        let check = self.lookup.poll(ctx, &self.campaigns);
        let check_drafts = matches!(
            check,
            lookup::ReaderCheck::Drafts | lookup::ReaderCheck::Added(_)
        );
        if matches!(check, lookup::ReaderCheck::Added(_)) {
            self.library.plain_note_added();
        }
        let index = self.lookup.index();
        let generation = index.as_ref().map(|index| index.generation());
        let members = &mut self.party.by_hand;
        members.find_portraits(generation, |text| index.as_ref()?.portrait(text));
        // Check open drafts as soon as a watch reports a change. Only a typed
        // World file also has a Library row to follow when Lookup finishes.
        let reload = std::mem::take(&mut self.lookup.files_changed);
        let catalogue = match &check {
            lookup::ReaderCheck::Catalogue(change) if !reload => Some(change),
            _ => None,
        };
        if reload
            || check_drafts && self.library.needs_file_check()
            || catalogue.is_some_and(|change| self.library.needs_catalogue(change))
        {
            let modules = self.campaigns.modules().iter();
            for root in modules.map(|module| &*module.path).chain(root) {
                self.library.refresh_destination(root);
            }
        } else if let lookup::ReaderCheck::Updated(edit) = &check
            && let Some(campaign) = &open
        {
            self.library.follow_watched(campaign, edit);
        }
        if reload
            || check_drafts && self.campaign_content.needs_file_check()
            || catalogue.is_some_and(|change| self.campaign_content.needs_catalogue(change))
        {
            self.campaign_content.refresh_destination();
        }
        if reload || check_drafts && self.encounters.needs_file_check() || catalogue.is_some() {
            self.encounters.refresh_content(&self.campaigns, catalogue);
        } else if let lookup::ReaderCheck::Added(entry) = check
            && let Some(campaign) = &open
        {
            self.encounters.add_plain_name(campaign, &entry);
        }
        ctx.put(requests::LINK_INDEX, index);
        self.encounters.poll(ctx, &self.campaigns);
        self.lookup.library_waits = self.library.draft_stays();
        let running = self.running_fight();
        // The sessions' poll can let go of a closing fight's session before it is written.
        let closing = self.sessions.running.is_some() && running.is_none();
        let closing = closing.then(|| self.sessions.run_destination());
        self.sessions.running = running;
        self.processing.poll(ctx);
        self.processing.recording_now = self.sessions.recording();
        self.sessions
            .poll_with_runs(ctx, open.as_ref(), &mut self.timeline, || {
                self.encounters.saved_runs()
            });
        // The index of another campaign would make each note of this one a new note.
        let of_open = |index: &std::sync::Arc<lookup::ContentIndex>| {
            let read = index.campaign.as_ref().map(|campaign| campaign.id);
            read.is_some() && read == open.as_ref().map(|campaign| campaign.id)
        };
        if let Some(index) = self.lookup.index().filter(of_open) {
            self.sessions.follow_evening(&index);
        }
        self.encounters.plans_read(self.sessions.planned());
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
        self.tracker_forms
            .acts
            .campaign(open.as_ref().map(|open| open.id));
        let again = trackers::poll(trackers, index, open.as_ref(), played, &self.timeline);
        if again && self.tracker_forms.blocked().is_some() {
            self.tracker_forms.error = self.tracker_comment();
        }
        self.follow_fight(closing);
        self.encounters.follow_continue_rule(&self.timeline);
        // Build the session index before looking up the places of the waiting rests.
        let current = self.sessions.gv_list_playing();
        let setup = self
            .encounters
            .run()
            .filter(|run| run.state().phase == encounter_run::Phase::Setup)
            .map(|run| self.sessions.fight_destination(run.page.setup_session))
            .unwrap_or(current);
        let session = if self.page == Page::Run {
            setup
        } else {
            current
        };
        self.update_carry(session);
        // After the start of play gave the rests their order.
        let trackers = &self.trackers;
        let written = |session| trackers.written_in(session);
        (self.sessions).follow_start(&self.timeline, trackers.revision(), written);
        // Never write another session’s preview into a setup behind the current page.
        if session == setup {
            self.update_setup();
        }
    }

    pub(crate) fn running_fight(&self) -> Option<Uuid> {
        let run = self.encounters.run()?;
        (run.state().phase == encounter_run::Phase::Running).then(|| run.id())
    }

    fn follow_fight(&mut self, closing: Option<Option<Uuid>>) {
        let fact = self.encounters.run().map(encounter_run::Run::timeline_fact);
        if fact == self.timeline.open_fight {
            return;
        }
        self.recover_fight_event();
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

    fn recover_fight_event(&mut self) {
        // A failed first write may be the only record of this run's event.
        if self.timeline.open_fight.is_none()
            && let Some(drafts) = self.recovery.drafts_mut()
            && drafts.campaign() == self.campaigns.active_id()
        {
            self.timeline.recover(drafts);
        }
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
        self.rolled = None;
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
        }
        Some(left)
    }
}

fn refused_join(run: &encounter_run::Run, reason: String) -> String {
    match run.save_problem() {
        Some(problem) if !reason.contains(&problem) => {
            format!("{reason} The fight is not saved. {problem}")
        }
        _ => reason,
    }
}
