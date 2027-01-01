use super::Button;
use crate::Page::{self, *};
use crate::design::{
    Acts, ResultOrder,
    acts::{self, Choice, RedoPreview, undo_result},
};
use crate::gui::{SplatRoot, keys, pages};
use crate::sessions::page::{RewardRow, event_key, road_key};
use crate::{CampaignTab, SettingsTab};
use gpui::{App, Context, KeyDownEvent, Window};
use std::sync::Arc;

pub fn undo_button(button: Button, press: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    let mut button = button
        .icon(crate::gui::icons::UNDO)
        .on_click(move |_, window, cx| {
            let in_bar = super::results::pressed_in_bar(window, cx);
            press(window, cx);
            if in_bar {
                super::results::undone(window, cx);
            }
        });
    button.undo = true;
    button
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
    fn location(
        self,
        root: &mut SplatRoot,
        step: &Choice,
        cx: &Context<SplatRoot>,
    ) -> (&'static str, bool) {
        let (id, owner) = (step.id, step.owner.as_str());
        let app = &root.app;
        let session = app.sessions.gv_selected();
        let plan = app.page == Sessions && app.sessions.agenda_open();
        let account = app.page == Settings && app.settings_tab == SettingsTab::Account;
        let campaign = |tab| app.page == Campaign && app.campaign_tab() == tab;
        let world = || pages::world::reading(root);
        let lookup = || pages::lookup::reading(root);
        let reader_add = || {
            pages::encounters::add_to::reader_owns(root, id) && super::results::shows_undo(cx, id)
        };
        let tracker_result =
            || app.lookup.on_trackers() || app.page == Screen && super::results::shows_undo(cx, id);
        match self {
            Rows => (
                Encounters.name(),
                app.page == Encounters && app.encounters.owns_row_act(owner) || reader_add(),
            ),
            On(Timeline) => {
                let plan = plan && app.timeline.shows_act(owner, session);
                let on_page = app.page == Timeline;
                // Only the event’s open form shows its words. Redo of an add
                // can also restore the absent event into an empty editor.
                if app.timeline.needs_open_event(id) {
                    let editor = match app.timeline_page.selected.as_deref() {
                        Some(event) => event == owner,
                        None => app.timeline.position(owner).is_none(),
                    };
                    let open = on_page && !app.timeline.conflict() && editor
                        || plan && app.sessions.open_plan_row() == Some(owner);
                    return (Timeline.name(), open);
                }
                let act = tracker_result() && app.trackers.shows_event(id)
                    || plan
                    || app.page == Sessions
                        && !app.sessions.agenda_open()
                        && app.sessions.event_act == Some(id)
                    || app.page == Party && app.shows_rest(&crate::rests::AskedIn::Party, id)
                    || app.page == Screen && pages::screen::shows_rest(root, id);
                (Timeline.name(), on_page || act)
            }
            On(Sessions) => {
                let here = root.shows_session_results() && app.sessions.shown_owners()(owner);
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
                    && pages::encounters::plan_act(app).is_some_and(|act| act.id == id);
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
                app.page == Encounters && !app.encounters.editor_covers(owner) || reader_add(),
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
                        || app.page == Sessions
                            && files.shows_act(owner, root.pages.sessions.made_note, false)
                        || app.page == Library
                            && files.shows_act(owner, app.library.open_id(), false)
                        || lookup().is_some() && files.shows_act(owner, lookup(), false),
                )
            }
            Trackers => (
                "Trackers",
                tracker_result() || app.page == Screen && pages::screen::shows_tracker(root, id),
            ),
            History => (
                "Original house rule note",
                crate::trackers::history::owner(owner)
                    .is_some_and(|note| world() == Some(note) || lookup() == Some(note)),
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

type ShowCopy<'a> = &'a dyn Fn(ResultOrder, &str, &Arc<str>, RedoPreview);

enum Command<'a> {
    Find(bool, Option<Choice>),
    Refused(bool, Option<Choice>),
    Copies(ShowCopy<'a>),
    Take(ResultOrder, Option<(ResultOrder, String)>),
    /// Whether the store has this act, and whether it applies now.
    #[cfg(test)]
    Holds(ResultOrder, Option<bool>),
}

impl Command<'_> {
    fn visit<W: ?Sized>(&mut self, owner: &mut W, store: fn(&mut W) -> &mut Acts<W>) {
        match self {
            Self::Find(redo, found) => *found = store(owner).next(*redo),
            Self::Refused(false, found) => *found = store(owner).refused(),
            Self::Refused(true, found) => *found = store(owner).refused_redo(),
            Self::Copies(show) => {
                for (id, result, text, preview) in store(owner).copies() {
                    show(id, result, text, preview);
                }
            }
            Self::Take(id, why) => *why = undo_result(owner, store, *id),
            #[cfg(test)]
            Self::Holds(id, applied) => *applied = store(owner).applied(*id),
        }
    }

    fn rows(&mut self, page: &mut splat_encounters_ui::encounters::Encounters) {
        match self {
            Self::Take(id, why) if page.open.row_acts.applied(*id).is_none() => {
                if let Some((owner, _)) = page.parked_row_owner(*id) {
                    *why = page.take_parked_row(owner, *id);
                    return;
                }
            }
            #[cfg(test)]
            Self::Holds(id, applied) if page.open.row_acts.applied(*id).is_none() => {
                *applied = page.parked_row_owner(*id).map(|(_, applied)| applied);
                return;
            }
            _ => {}
        }
        self.visit(page, |s| &mut s.open.row_acts);
        let retry = matches!(self, Self::Refused(..));
        if let Self::Find(redo, found) | Self::Refused(redo, found) = self
            && let Some(step) = page.parked_row_step(*redo, retry)
            && found.as_ref().is_none_or(|current| {
                if retry && *redo {
                    step.order < current.order
                } else {
                    (step.order, step.id) > (current.order, current.id)
                }
            })
        {
            *found = Some(step);
        }
    }

    fn fight(&mut self, app: &mut crate::Splat) {
        let Some(run) = app.encounters.run() else {
            return;
        };
        match self {
            // The words of a fight's step also stand after `Undo:`, so they have no full stop.
            Self::Find(redo, found) => {
                *found = run.next_action(*redo).map(|step| Choice {
                    label: format!("{}.", step.label),
                    ..step
                })
            }
            // A fight stops at its own refused step.
            Self::Refused(..) | Self::Copies(_) => {}
            Self::Take(id, why) => *why = app.take_run_action(*id).map(|reason| (*id, reason)),
            #[cfg(test)]
            Self::Holds(id, applied) => *applied = run.step_applied(*id),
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
    Rows => q.rows(&mut r.app.encounters),
    InCampaign(CampaignTab::RunSettings) => q.visit(&mut r.app.encounters, |s| s.settings_acts()),
    Fight => q.fight(&mut r.app),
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
    Thread => q.visit(r, |s| &mut s.pages.world.made),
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
    held: Held,
    armed: Option<(ResultOrder, bool)>,
    /// The step that met the lock of the list of campaigns. The keys go past it and the older steps
    /// of that list until the list is open again. A newer one still says why it stays.
    locked: Option<ResultOrder>,
    /// The letters that the DM saw the question for, and pressed again. The key does not ask for them
    /// again, also when that press took no act: it met the lock, or a change was still being saved.
    confirmed: Option<ResultOrder>,
    pub notice: Option<String>,
    /// The pane can show this refusal for the first time on the next draw.
    refusal: Option<ResultOrder>,
    /// The act that the last press took or named.
    #[cfg(test)]
    pub answered: Option<ResultOrder>,
}

/// What the key took since it went down. A held key does not go on from one kind to the other.
#[derive(Default, PartialEq)]
enum Held {
    #[default]
    No,
    Letters,
    Act,
}

/// Where the keyboard is, for Ctrl+Z and Ctrl+Shift+Z. `Keyboard::of` is the one reader of the
/// window for them, and `Keyboard::taker` the one rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyboard {
    /// A dialog is open, or a menu over the run page.
    Asked,
    FindBar,
    /// A note with edits of its own, also when they are all taken back, or one beside a running
    /// fight. A document, or a field while an input method composes in it.
    Editor,
    /// A field of one line with edits of its own. The key takes the last edit or the last act,
    /// whichever is newer: `SplatRoot::edit_is_newer`.
    EditedField,
    /// A note with no edits of its own. The key never takes an act from here without a question.
    Note,
    /// A form that takes the place of the page and hides what a step changes.
    Form,
    /// Lookup, Trackers or Notes beside a running fight.
    BesideFight,
    /// The roster, the dock and Amount of a running fight.
    Fight,
    /// The page, and the note after `Prep` and `End play` until its first edit.
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taker {
    /// The place itself, also when it has nothing left to take back.
    Place,
    Fight,
    /// The latest change of all. `asks`: the first press names it, also when the page shows it.
    Latest {
        asks: bool,
    },
}

impl Keyboard {
    pub(crate) fn of(root: &SplatRoot, window: &Window, cx: &App) -> Self {
        let on_run = root.app.page == Run;
        if on_run && super::menu::any_open(window, cx)
            || root.app.window_dialog_open()
            || super::dialog::any_open(window, cx)
        {
            return Self::Asked;
        }
        if super::find::bar_has_keyboard(window) {
            return Self::FindBar;
        }
        let act_first = pages::sessions::note::act_first(root, window, cx);
        if act_first && !super::field::composing(window) {
            return Self::around(root, window);
        }
        let within = |name| super::field::in_context(name, window);
        // A field with no edits has nothing to replay. Amount keeps its number for the fight.
        // An edited field can be in a note with no edits.
        let edited = super::field::edited(window);
        let passes = super::field::unedited(window) && !edited || within("RunAmount");
        if !passes && edited {
            return Self::EditedField;
        }
        if !passes && (super::field::typing(window) || within("Input")) {
            return Self::Editor;
        }
        match Self::around(root, window) {
            place if !super::field::in_note(window) => place,
            // The key takes no step of the fight while the DM writes.
            Self::BesideFight | Self::Fight => Self::Editor,
            _ => Self::Note,
        }
    }

    /// The place around a field.
    fn around(root: &SplatRoot, window: &Window) -> Self {
        let within = |name| super::field::in_context(name, window);
        let on_run = root.app.page == Run;
        if super::pane_step::in_page_form(window) {
            return Self::Form;
        }
        let run = root.app.encounters.run();
        match on_run && run.is_some_and(pages::run::is_running) {
            true if within("Lookup") || within("NotesPanel") => Self::BesideFight,
            true => Self::Fight,
            false => Self::Page,
        }
    }

    fn taker(self) -> Taker {
        match self {
            Self::Asked | Self::FindBar | Self::Editor | Self::EditedField => Taker::Place,
            Self::Note | Self::Form => Taker::Latest { asks: true },
            Self::Fight => Taker::Fight,
            Self::BesideFight | Self::Page => Taker::Latest { asks: false },
        }
    }
}

/// The same keys apply to the text of a field and to its buttons and links.
pub(super) fn direction(event: &KeyDownEvent, cx: &App) -> Option<bool> {
    let redo = keys::is(keys::AppKey::Redo, event, cx);
    (redo || keys::is(keys::AppKey::Undo, event, cx)).then_some(redo)
}

impl SplatRoot {
    /// A hidden action needs a question. Its answer may already be beside the retry button.
    pub(crate) fn settle_refusal(&mut self, cx: &Context<Self>) {
        if self
            .undo
            .refusal
            .take()
            .is_some_and(|id| super::results::reveal_in_pane(cx, id))
        {
            self.undo.notice = None;
        }
    }

    /// A missing note or a changed canvas can hide its pane. Keep Copy in
    /// Recent actions even there, without presenting an undone act as done.
    pub(crate) fn report_redo_copies(&mut self, cx: &Context<Self>) {
        let show = |id, result: &str, text: &Arc<str>, preview| {
            let line = || super::acts::redo_copy(id, result, text.clone(), preview);
            super::results::report(cx, id, line, true);
        };
        let mut command = Command::Copies(&show);
        for (_, visit) in STORES {
            visit(self, &mut command);
        }
    }

    /// The DM did something else, so the key names a hidden change again.
    /// `can_act`: see `ResultOrder::input`.
    pub(crate) fn cancel_undo(&mut self, can_act: bool, cx: &mut Context<Self>) {
        if self.undo.notice.is_some() {
            self.undo = Keys {
                locked: self.undo.locked,
                confirmed: self.undo.confirmed,
                ..Default::default()
            };
            cx.notify();
        }
        self.undo.held = Held::No;
        ResultOrder::input(can_act);
    }

    pub(crate) fn undo_key_up(&mut self) {
        self.undo.held = Held::No;
    }

    pub(crate) fn undo_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(redo) = direction(event, cx) else {
            return;
        };
        let place = Keyboard::of(self, window, cx);
        self.take_key(redo, event.is_held, place.taker(), window, cx);
    }

    /// The binding of a field or a note comes before `undo_key`, so an act after the last edit of
    /// the field takes the key here, and so does an act while the note has no edits.
    pub(crate) fn undo_in_field(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = match Keyboard::of(self, window, cx) {
            Keyboard::EditedField if self.edit_is_newer(redo, window) => {
                if self.undo.held == Held::Act {
                    cx.stop_propagation();
                } else {
                    self.undo.held = Held::Letters;
                }
                return;
            }
            Keyboard::EditedField => Keyboard::around(self, window),
            // With nothing to take back the note keeps the key and says nothing.
            Keyboard::Note if self.next_or_refused(redo, false).is_some() => Keyboard::Note,
            Keyboard::Page if super::field::in_note(window) => Keyboard::Page,
            _ => return,
        };
        self.take_key(redo, false, place.taker(), window, cx);
    }

    fn take_key(
        &mut self,
        redo: bool,
        held: bool,
        mut taker: Taker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if taker == Taker::Place {
            return;
        }
        cx.stop_propagation();
        if held || self.undo.held != Held::No {
            return;
        }
        self.undo.held = Held::Act;
        super::menu::close_open_popup(window, cx);
        // From a field: the words that the DM typed in another field are newer than the act. The
        // save of those words came after them, so its act has them, also when its place is earlier.
        let mut letters = None;
        if !redo && matches!(taker, Taker::Latest { .. }) && super::field::typing(window) {
            let act = self.newest(redo, false);
            let act = act.map(|(act, ..)| act.order.max(act.id));
            letters = super::field::typed(window, cx)
                .filter(|at| Some(*at) > act && Some(*at) > self.undo.confirmed);
            if letters.is_some() {
                taker = Taker::Latest { asks: true };
            }
        }
        // Splat saves the texts before it asks for the lock, and a save can be an act. So it asks
        // only here, where no letter comes first, and the act of that save is no answer above.
        if self.undo.locked.is_some() && taker != Taker::Fight && self.leave_for_list().is_ok() {
            self.undo.locked = None;
        }
        let prior = self.undo.armed.take();
        self.undo.notice = self.step(redo, taker, prior, cx);
        if prior.is_some() && self.undo.armed.is_none() {
            self.undo.confirmed = self.undo.confirmed.max(letters);
        }
        cx.notify();
    }

    /// Whether the last edit of the field with the keyboard came after each act that the key can take.
    fn edit_is_newer(&mut self, redo: bool, window: &Window) -> bool {
        let fight = Keyboard::around(self, window).taker() == Taker::Fight;
        let edit = super::field::next_edit(redo, window);
        let act = self.newest(redo, fight).map(|(act, ..)| act.order);
        edit.is_some() && edit > act
    }

    /// The newest act that the key can take.
    fn newest(&mut self, redo: bool, fight: bool) -> Option<(Choice, Site, Visit)> {
        self.choose(fight, Command::Find(redo, None))
    }

    /// Both the note's key binding and the page must see the same retry.
    fn next_or_refused(&mut self, redo: bool, fight: bool) -> Option<(Choice, Site, Visit)> {
        match self.newest(redo, fight) {
            None if !fight => self.choose(false, Command::Refused(redo, None)),
            next => next,
        }
    }

    fn choose(&mut self, fight: bool, mut command: Command<'_>) -> Option<(Choice, Site, Visit)> {
        let locked = self.undo.locked;
        let retry_redo = matches!(command, Command::Refused(true, _));
        let entries = STORES.iter().filter_map(|(site, visit)| {
            if fight && !matches!(site, Fight) {
                return None;
            }
            visit(self, &mut command);
            let (Command::Find(_, step) | Command::Refused(_, step)) = &mut command else {
                return None;
            };
            Some((step.take()?, *site, *visit))
        });
        let passed = |site: &Site, id| matches!(site, CampaignList) && Some(id) <= locked;
        if retry_redo {
            entries.min_by_key(|(step, ..)| step.order)
        } else {
            entries.max_by_key(|(step, site, _)| (!passed(site, step.id), step.order, step.id))
        }
    }

    fn step(
        &mut self,
        redo: bool,
        taker: Taker,
        prior: Option<(ResultOrder, bool)>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.undo.refusal = None;
        let fight = taker == Taker::Fight;
        let covered = taker == (Taker::Latest { asks: true });
        if !fight && (self.app.party.reader.inventory.writing() || self.app.writes_campaign()) {
            return Some("The change is still being saved.".into());
        }
        // An open text card with no changes stays until the key acts.
        if !fight && !self.pages.canvas.text_unchanged() {
            self.pages.canvas.finish_text();
        }
        let verb = if redo { "redo" } else { "undo" };
        let Some((step, site, visit)) = self.next_or_refused(redo, fight) else {
            if fight && let Some(label) = self.app.encounters.run()?.retry_label(redo) {
                return Some(format!("Use “{label}” to try again."));
            }
            if !redo
                && !fight
                && self.app.page == Encounters
                && self.app.encounters.count_stops_undo()
                && self
                    .app
                    .encounters
                    .row_results()
                    .any(|act| super::results::shows_undo(cx, act.id))
            {
                return Some(
                    "The count changed. Use the Undo button for the earlier action.".into(),
                );
            }
            return Some(format!("Nothing more to {verb}."));
        };
        let (where_, in_view) = site.location(self, &step, cx);
        let here = in_view && !covered;
        let history = matches!(site, History)
            .then(|| pages::trackers::history::undo_place(self, &step.owner))
            .flatten();
        let where_ = history.as_deref().unwrap_or(where_);
        let id = step.id;
        #[cfg(test)]
        self.undo.answered.replace(id);
        // The start of play is no small step: the key names it also where the DM sees it.
        let start = matches!(site, On(Sessions)) && self.app.sessions.is_start(id);
        // The fight stops at its own refused step.
        let asks = !here || start || !fight && acts::past_refused(id, redo);
        if asks && prior != Some((id, redo)) {
            self.undo.armed = Some((id, redo));
            return Some(format!("{where_} · {} Press again to {verb}.", step.label));
        }
        if !fight {
            self.pages.canvas.finish_text();
            acts::go_past_refused(redo);
        }
        match site {
            // A delayed write shows its answer beside the action.
            Inventory if !in_view => self.show_page(Party, cx),
            InCampaign(CampaignTab::Packages) if !here && step.owner == "apply" => {
                self.app.open_campaign(CampaignTab::Packages)
            }
            CampaignList => {
                // A lock ends by itself, so the step does not keep it as its refusal.
                if let Err(reason) = self.leave_for_list() {
                    acts::tried(id, redo, true);
                    self.undo.locked = self.undo.locked.max(Some(id));
                    return Some(reason.into());
                }
            }
            Board if !(pages::canvas::guard().allow)(self) => return None,
            On(World | Library) | Thread | WorldNote | NoteFile | Lookup | LookupNote
            | Property => pages::world::protect(self),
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
        if matches!(site, Trackers) && why.is_none() {
            pages::trackers::show_changed(self, &step.owner);
        }
        // Even a visible owner can have a scrolling footer.
        let (order, why) = why?;
        self.undo.refusal = Some(order);
        if !covered && site.location(self, &step, cx).1 {
            return None;
        }
        // A refused Undo keeps its button in its own pane, outside Recent actions.
        if !redo
            && matches!(site, Trackers | History)
            && why.starts_with(crate::trackers::RULES_CHANGED)
        {
            return Some(format!("{where_} · {why}"));
        }
        Some(why)
    }
}

/// Whether a store that the keys reach has this act, and whether it applies now.
#[cfg(test)]
pub(crate) fn holds(root: &mut SplatRoot, id: ResultOrder) -> Option<bool> {
    STORES.iter().find_map(|(_, visit)| {
        let mut command = Command::Holds(id, None);
        visit(root, &mut command);
        match command {
            Command::Holds(_, applied) => applied,
            _ => unreachable!(),
        }
    })
}

/// The named button of this act: its Undo while it applies, else its Redo.
#[cfg(test)]
pub(crate) fn press(root: &mut SplatRoot, id: ResultOrder) {
    for (_, visit) in STORES {
        let mut command = Command::Holds(id, None);
        visit(root, &mut command);
        if matches!(command, Command::Holds(_, Some(_))) {
            return visit(root, &mut Command::Take(id, None));
        }
    }
}

#[cfg(test)]
impl SplatRoot {
    /// The step that the key takes next on a page without a running fight.
    pub(crate) fn next_step(&mut self, redo: bool) -> Option<(ResultOrder, String)> {
        let (step, ..) = self.newest(redo, false)?;
        Some((step.id, step.label))
    }

    /// Takes that step, as the second press does. Gives the words that the DM then sees.
    pub(crate) fn take_step(&mut self, redo: bool, cx: &mut Context<Self>) -> Option<String> {
        let (id, _) = self.next_step(redo)?;
        cx.notify();
        self.step(redo, Taker::Latest { asks: false }, Some((id, redo)), cx)
    }
}
