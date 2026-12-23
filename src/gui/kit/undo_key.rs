use super::Button;
use crate::Page::{self, *};
use crate::design::{Acts, ResultOrder, acts::travel};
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

struct Choice {
    id: ResultOrder,
    label: String,
    owner: String,
}

impl Site {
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
                (app.page == Encounters || plan && group)
                    && app.encounters.row_results().any(|act| act.id == id),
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
                (Sessions.name(), here || link || reward || task)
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
                let editing = c.editing().is_some_and(|id| owner == id.to_string());
                let local = c.form_open && !c.import_open() && owner == "local";
                (
                    Settings.name(),
                    account && (editing || local)
                        || campaign(CampaignTab::Link) && editing && c.editing_active(),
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
            InCampaign(tab) => (Campaign.name(), campaign(tab)),
            DraftReview => ("Discarded drafts", false),
        }
    }
}

enum Command {
    Find(bool, Option<ResultOrder>, Option<Choice>),
    Take(ResultOrder, Option<String>),
}

impl Command {
    fn visit<W: ?Sized>(&mut self, owner: &mut W, store: fn(&mut W) -> &mut Acts<W>) {
        match self {
            Self::Find(redo, after, found) => {
                *found = store(owner)
                    .next_after(*redo, *after)
                    .map(|(id, label, owner)| Choice {
                        id,
                        label: label.into(),
                        owner: owner.into(),
                    });
            }
            Self::Take(id, why) => *why = travel(owner, store, *id, true),
        }
    }

    fn fight(&mut self, run: &mut crate::encounter_run::Run) {
        match self {
            Self::Find(redo, _, found) => {
                *found = run.next_action(*redo).map(|(id, label)| Choice {
                    id,
                    label: label.into(),
                    owner: String::new(),
                });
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
    History => q.visit(&mut r.app.trackers, |s| &mut s.deleted),
    On(World) => q.visit(&mut r.app.world_page, |s| &mut s.acts),
    WorldNote => q.visit(&mut r.app.world_page.reader, |s| &mut s.acts),
    NoteFile => q.visit(&mut r.app.world_page.files, |s| &mut s.acts),
    Thread => q.visit(&mut r.pages.world.threads, |s| &mut s.acts),
    Lookup => q.visit(&mut r.app.lookup, |s| &mut s.acts),
    LookupNote => q.visit(&mut r.app.lookup.reader, |s| &mut s.acts),
    Board => q.visit(&mut r.pages.canvas, |s| &mut s.active.acts),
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
    pub passed: Option<(ResultOrder, bool)>,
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
        // GPUI passes on the key only when the field has no edit left to replay.
        let stack = window.context_stack();
        let in_field = super::field::typing(window) || stack.iter().any(|k| k.contains("Input"));
        if in_field && !stack.iter().any(|k| k.contains("RunAmount")) {
            return;
        }
        cx.stop_propagation();
        if event.is_held || std::mem::replace(&mut self.undo.held, true) {
            return;
        }
        super::menu::close_open_popup(window, cx);
        let prior = self.undo.armed.take();
        self.undo.notice = self.step(redo, prior);
        cx.notify();
    }

    fn step(&mut self, redo: bool, prior: Option<(ResultOrder, bool)>) -> Option<String> {
        let fight = self.app.page == Run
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
        let after = self
            .undo
            .passed
            .filter(|(_, direction)| *direction == redo)
            .map(|(id, _)| id);
        let entries = STORES.iter().filter_map(|(site, visit)| {
            if fight && !matches!(site, Fight) {
                return None;
            }
            let mut command = Command::Find(redo, after, None);
            visit(self, &mut command);
            let Command::Find(_, _, Some(step)) = command else {
                return None;
            };
            Some((step, *site, *visit))
        });
        let next = ResultOrder::pick(entries, redo, |e| e.0.id);
        let verb = if redo { "redo" } else { "undo" };
        let Some((step, site, visit)) = next else {
            return Some(format!("Nothing more to {verb}."));
        };
        let (where_, here) = site.location(self, &step);
        let Choice { id, label, owner } = step;
        // These answers arrive on a later frame. Keep both the write and any
        // refusal on the page that can show them.
        let local = match site {
            Inventory => Some("Party"),
            InCampaign(CampaignTab::Packages) if owner == "apply" => Some("Campaign → Packages"),
            _ => None,
        };
        if !here && let Some(page) = local {
            self.undo.passed = Some((id, redo));
            return Some(format!("{label} Go to {page} to {verb}."));
        }
        if !here && prior != Some((id, redo)) {
            self.undo.armed = Some((id, redo));
            return Some(format!("{where_} · {label} Press again to {verb}."));
        }
        match site {
            CampaignList => {
                if let Some(reason) = pages::settings::campaign_list::list_lock(self) {
                    return Some(reason.into());
                }
                if !self.can_leave_campaign() {
                    return None;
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
        // A visible owner already shows the reason beside its retry button.
        why.filter(|_| !here)
    }
}
