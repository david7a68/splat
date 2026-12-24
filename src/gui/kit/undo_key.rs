use super::Button;
use crate::Page::{self, *};
use crate::design::{
    Acts, ResultOrder,
    acts::{Choice, undo},
};
use crate::gui::{SplatRoot, keys, pages};
use crate::sessions::page::{RewardRow, event_key, road_key};
use crate::{CampaignTab, SettingsTab};
use gpui::{App, Context, KeyDownEvent, Window};

pub fn undo_button(button: Button, press: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    button
        .icon(crate::gui::icons::UNDO)
        .on_click(move |_, window, cx| press(window, cx))
}

#[derive(Clone, Copy)]
enum Site {
    On(Page),
    Inventory,
    Lookup,
    Trackers,
    History,
    Board,
    Property,
    WorldNote,
    LookupNote,
    NoteFile,
    Rows,
    Thread,
    CampaignForm,
    InCampaign(CampaignTab),
    DraftReview,
    Fight,
    CampaignList,
}
use Site::*;

impl Site {
    /// The name of the place, and whether the DM sees there what the step changes.
    fn location(self, root: &mut SplatRoot, step: &Choice) -> (&'static str, bool) {
        let (id, owner) = (step.id, step.owner.as_str());
        let app = &root.app;
        let session = app.sessions.gv_selected();
        let plan = app.page == Sessions && app.sessions.agenda_open();
        let group = app
            .sessions
            .gv_editing_group_here(app.encounters.group_open_in_plan());
        let account = app.page == Settings && app.settings_tab == SettingsTab::Account;
        let campaign = |tab| app.page == Campaign && app.campaign_tab() == tab;
        let world = || pages::world::reading(root);
        let lookup = || pages::lookup::reading(root);
        match self {
            Rows => (
                if app.encounters.group_open_in_plan() {
                    Sessions.name()
                } else {
                    Encounters.name()
                },
                (app.page == Encounters || plan && group) && app.encounters.owns_row_act(owner),
            ),
            On(Encounters)
                if plan
                    && (group
                        || app.sessions.group_session == session
                            && app
                                .encounters
                                .group_discard_in_plan()
                                .is_some_and(|act| act.id == id)) =>
            {
                (Sessions.name(), true)
            }
            On(Timeline) => (
                Timeline.name(),
                app.page == Timeline
                    || (app.lookup.on_trackers() || app.page == Screen)
                        && app.trackers.shows_event(id)
                    || plan && !group && app.timeline.shows_act(owner, session)
                    || app.page == Sessions && !plan && app.sessions.event_act == Some(id)
                    || app.page == Party && app.shows_rest(&crate::rests::AskedIn::Party, id)
                    || app.page == Screen && pages::screen::shows_rest(root, id),
            ),
            On(Sessions) => {
                let here = (app.page == Sessions || root.notes_beside())
                    && app.sessions.shown_owners()(owner);
                let link = app.page == Timeline
                    && app.timeline_page.selected.as_deref().is_some_and(|event| {
                        owner == event_key(event)
                            || app
                                .sessions
                                .acts
                                .of(road_key(event))
                                .is_some_and(|act| act.id == id)
                    });
                let app = &mut root.app;
                let ended = app.encounters.run().filter(|run| run.ended());
                let reward = app.page == Run
                    && ended.is_some_and(|run| {
                        let row = app.sessions.gv_run_rewards(&mut app.timeline, run.id());
                        matches!(row, Ok(Some(RewardRow::Ready(row, _))) if row.undo == Some(id))
                    });
                let task = app.page == Screen
                    && app
                        .sessions
                        .gv_explicit_play()
                        .is_some_and(|note| owner == format!("scene-task:{note}"));
                let listed = app.page == Encounters
                    && !app.encounters.editor_open()
                    && app.sessions.planned_act().is_some_and(|act| act.id == id);
                (Sessions.name(), here || link || reward || task || listed)
            }
            On(World) => (
                World.name(),
                app.page == World && app.world_page.shows_act(owner),
            ),
            Thread => (
                World.name(),
                world().is_some_and(|id| owner.contains(&id.to_string())),
            ),
            On(Library) => (
                Library.name(),
                app.page == Library && app.library.shows_act(owner),
            ),
            On(Settings) => (
                Settings.name(),
                app.page == Settings && app.settings_tab == SettingsTab::Recording,
            ),
            Inventory => (Party.name(), app.page == Party),
            On(Encounters) => (
                Encounters.name(),
                app.page == Encounters && !app.encounters.editor_covers(owner)
                    || pages::encounters::add_to::shows(root, id),
            ),
            On(page) => (page.name(), app.page == page),
            Lookup => ("Lookup", app.lookup.drawn() && !app.lookup.on_trackers()),
            WorldNote => (
                "World",
                app.page == World && app.world_page.reader.shows_act(owner, world()),
            ),
            LookupNote => (
                "Lookup",
                lookup().is_some() && app.lookup.reader.shows_act(owner, lookup()),
            ),
            NoteFile => {
                let files = &app.world_page.files;
                (
                    "World",
                    app.page == World && files.shows_act(owner, world(), true)
                        || app.page == Library
                            && files.shows_act(owner, app.library.open_id(), false)
                        || lookup().is_some() && files.shows_act(owner, lookup(), false),
                )
            }
            Trackers => ("Trackers", app.lookup.on_trackers() || app.page == Screen),
            History => (
                "Trackers",
                [world(), lookup()]
                    .into_iter()
                    .flatten()
                    .any(|note| owner.starts_with(&note.to_string())),
            ),
            Board => (
                "Canvas",
                pages::canvas::shown(root) && root.pages.canvas.shown_owners()(owner),
            ),
            Property => (
                "Canvas",
                pages::canvas::shown(root) && pages::canvas::shows_property(root, owner),
            ),
            Fight => (
                Run.name(),
                app.page == Run
                    || app
                        .encounters
                        .run()
                        .is_some_and(|run| run.strip_undo() == Some(id)),
            ),
            CampaignList => (Settings.name(), account),
            CampaignForm => {
                let c = &app.campaigns;
                let open = c.active_id().is_some_and(|id| owner == id.to_string());
                (
                    Settings.name(),
                    account || campaign(CampaignTab::Link) && open,
                )
            }
            InCampaign(CampaignTab::RunSettings) => {
                let tab = if crate::encounters::Encounters::rules_form(owner) {
                    CampaignTab::RunSettings
                } else {
                    CampaignTab::Link
                };
                let made = app.lookup.on_trackers()
                    && app.encounters.made_rule().is_some_and(|act| act.id == id);
                (Campaign.name(), campaign(tab) || made)
            }
            InCampaign(CampaignTab::Packages) => {
                ("Campaign → Packages", campaign(CampaignTab::Packages))
            }
            InCampaign(tab) => (Campaign.name(), campaign(tab)),
            DraftReview => ("Discarded drafts", false),
        }
    }
}

enum Command {
    Find(bool, Option<Choice>),
    Take(ResultOrder, Option<String>),
}

impl Command {
    fn visit<W: ?Sized>(&mut self, owner: &mut W, store: fn(&mut W) -> &mut Acts<W>) {
        match self {
            Self::Find(redo, found) => *found = store(owner).next(*redo),
            Self::Take(id, why) => *why = undo(owner, store, *id),
        }
    }

    fn fight(&mut self, run: &mut crate::encounter_run::Run) {
        match self {
            // The words of a fight's step also stand after `Undo:`, so they have no full stop.
            Self::Find(redo, found) => {
                *found = run.next_action(*redo).map(|step| Choice {
                    label: format!("{}.", step.label),
                    ..step
                })
            }
            Self::Take(id, why) => *why = run.take_action(*id),
        }
    }
}

type Visit = fn(&mut SplatRoot, &mut Command);

// One row per store. Reader occurs three times, in World, Lookup and Canvas.
macro_rules! stores {
    (|$r:ident, $q:ident| $($site:expr => $visit:expr,)*) => {
        const STORES: &[(Site, Visit)] = &[$(($site, |$r, $q| $visit)),*];
    };
}

stores! { |r, q|
    On(Screen) => q.visit(&mut r.app.screen, |s| &mut s.acts),
    On(Encounters) => q.visit(&mut r.app.encounters, |s| &mut s.acts),
    Rows => q.visit(&mut r.app.encounters, |s| &mut s.open.row_acts),
    InCampaign(CampaignTab::RunSettings) => q.visit(&mut r.app.encounters, |s| s.settings_acts()),
    Fight => if let Some(run) = r.app.encounters.run_mut() {
        q.fight(run)
    },
    On(Sessions) => q.visit(&mut r.app.sessions, |s| &mut s.acts),
    Thread => q.visit(&mut r.app.sessions, |s| &mut s.thread_acts),
    On(Timeline) => q.visit(&mut r.app.timeline, |s| &mut s.acts),
    Trackers => q.visit(&mut r.app.trackers, |s| &mut s.acts),
    Trackers => q.visit(&mut r.app, |s| &mut s.tracker_forms.acts),
    History => q.visit(&mut r.app.trackers, |s| &mut s.deleted),
    On(World) => q.visit(&mut r.app.world_page, |s| &mut s.acts),
    WorldNote => q.visit(&mut r.app.world_page.reader, |s| &mut s.acts),
    NoteFile => q.visit(&mut r.app.world_page.files, |s| &mut s.acts),
    Thread => q.visit(&mut r.pages.world.threads, |s| &mut s.acts),
    Lookup => q.visit(&mut r.app.lookup, |s| &mut s.acts),
    LookupNote => q.visit(&mut r.app.lookup.reader, |s| &mut s.acts),
    Board => q.visit(r, |s| &mut s.pages.canvas.active.acts),
    Property => if let Some(reader) = r.pages.canvas.property_reader() {
        q.visit(reader, |s| &mut s.acts)
    },
    On(Party) => q.visit(&mut r.app.party, |s| &mut s.acts),
    On(Party) => q.visit(&mut r.app.party.by_hand, |s| &mut s.acts),
    Inventory => q.visit(&mut r.app.party.reader.inventory, |s| &mut s.acts),
    On(Library) => q.visit(&mut r.app as &mut crate::library::World, |s| &mut s.library().0.acts),
    On(Library) => q.visit(r, |s| &mut s.pages.library.added),
    CampaignList => q.visit(&mut r.app.campaigns, |s| &mut s.acts),
    CampaignForm => q.visit(&mut r.app.campaigns, |s| &mut s.forms),
    InCampaign(CampaignTab::Link) => q.visit(&mut r.app.campaigns, |s| &mut s.links),
    InCampaign(CampaignTab::Packages) => q.visit(&mut r.app.campaigns, |s| &mut s.packages),
    InCampaign(CampaignTab::Packages) => q.visit(&mut r.app.campaign_content, |s| &mut s.acts),
    On(Settings) => q.visit(&mut r.app.processing, |s| &mut s.acts),
    DraftReview => q.visit(r, |s| &mut s.draft_review.acts),
}

#[derive(Default)]
pub(crate) struct Keys {
    pub held: bool,
    armed: Option<(ResultOrder, bool)>,
    pub notice: Option<String>,
}

impl SplatRoot {
    pub(crate) fn undo_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let redo = keys::is(keys::AppKey::Redo, event, cx);
        if !redo && !keys::is(keys::AppKey::Undo, event, cx)
            || self.app.page == Run && super::menu::any_open(window, cx)
            || self.app.window_dialog_open()
            || super::dialog::any_open(window, cx)
            || super::find::bar_has_keyboard(window)
        {
            return;
        }
        // GPUI passes on the key only when the field has no edit left to replay. A field with edits
        // keeps both keys, so one press too many takes back nothing elsewhere.
        let stack = window.context_stack();
        let in_field = super::field::typing(window) || stack.iter().any(|k| k.contains("Input"));
        let passes =
            super::field::unedited(window) || stack.iter().any(|k| k.contains("RunAmount"));
        if in_field && !passes {
            return;
        }
        cx.stop_propagation();
        if event.is_held || std::mem::replace(&mut self.undo.held, true) {
            return;
        }
        super::menu::close_open_popup(window, cx);
        let prior = self.undo.armed.take();
        // In the panel beside a fight the DM steps through all changes, as on the other pages.
        let beside = |k: &gpui::KeyContext| k.contains("Lookup") || k.contains("NotesPanel");
        let fight = self.app.page == Run && !stack.iter().any(beside);
        // A form over the page hides what the step changes, so there the first press only names it.
        let covered = super::pane_step::in_page_form(window);
        self.undo.notice = self.step(redo, covered, fight, prior, cx);
        cx.notify();
    }

    fn step(
        &mut self,
        redo: bool,
        covered: bool,
        fight: bool,
        prior: Option<(ResultOrder, bool)>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let fight = fight
            && self
                .app
                .encounters
                .run()
                .is_some_and(pages::run::is_running);
        if !fight
            && (self.app.party.reader.inventory.writing() || self.app.campaign_content.applying())
        {
            return Some("The change is still being saved.".into());
        }
        if !fight {
            self.pages.canvas.finish_text();
        }
        let entries = STORES.iter().filter_map(|(site, visit)| {
            if fight && !matches!(site, Fight) {
                return None;
            }
            let mut command = Command::Find(redo, None);
            visit(self, &mut command);
            let Command::Find(_, Some(step)) = command else {
                return None;
            };
            Some((step, *site, *visit))
        });
        let next = entries.max_by_key(|e| e.0.order);
        let verb = if redo { "redo" } else { "undo" };
        let Some((step, site, visit)) = next else {
            return Some(format!("Nothing more to {verb}."));
        };
        let (where_, in_view) = site.location(self, &step);
        let here = in_view && !covered;
        let id = step.id;
        if !here && prior != Some((id, redo)) {
            self.undo.armed = Some((id, redo));
            return Some(format!("{where_} · {} Press again to {verb}.", step.label));
        }
        match site {
            // A delayed write shows its answer beside the action.
            Inventory if !in_view => self.show_page(Party, cx),
            InCampaign(CampaignTab::Packages) if !here && step.owner == "apply" => {
                self.app.open_campaign(CampaignTab::Packages)
            }
            CampaignList => {
                if let Err(reason) = self.leave_for_list() {
                    self.app.campaigns.acts.blocked(id, reason);
                    return (!here).then(|| reason.into());
                }
            }
            On(World) | Thread | WorldNote | NoteFile | Lookup | LookupNote | Board | Property => {
                pages::world::protect(self)
            }
            Trackers => {
                pages::trackers::keep_place(self);
            }
            _ => {}
        }
        let mut command = Command::Take(id, None);
        visit(self, &mut command);
        let Command::Take(_, why) = command else {
            unreachable!()
        };
        // A visible owner already shows the reason.
        why.filter(|_| covered || !site.location(self, &step).1)
    }
}
