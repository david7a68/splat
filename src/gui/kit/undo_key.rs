use super::Button;
use crate::Page::{self, *};
use crate::design::{Acts, ResultOrder, acts::travel};
use crate::gui::{SplatRoot, keys, pages};
use gpui::{App, Context, KeyDownEvent, Window};

pub fn undo_button(button: Button, press: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    button
        .icon(crate::gui::icons::UNDO)
        .on_click(move |_, window, cx| press(window, cx))
}

#[derive(Clone, Copy)]
enum Site {
    On(Page),
    Lookup,
    Trackers,
    Board,
    CampaignList,
}
use Site::*;

impl Site {
    fn location(self, root: &SplatRoot, id: ResultOrder) -> (&'static str, bool) {
        let app = &root.app;
        match self {
            On(Encounters)
                if app.page == Sessions
                    && app.sessions.agenda_open()
                    && (app.encounters.group_open_in_plan()
                        || app
                            .encounters
                            .group_discard_in_plan()
                            .is_some_and(|act| act.id == id)) =>
            {
                (Sessions.name(), true)
            }
            On(Timeline) => (
                Timeline.name(),
                app.page == Timeline || app.page == Sessions && app.sessions.agenda_open(),
            ),
            On(page) => (
                page.name(),
                app.page == page || page == Sessions && root.notes_beside(),
            ),
            Lookup => ("Lookup", app.lookup.drawn() && !app.lookup.on_trackers()),
            Trackers => ("Trackers", app.lookup.on_trackers() || app.page == Screen),
            Board => ("Canvas", pages::canvas::shown(root)),
            CampaignList => ("Settings", app.page == Settings),
        }
    }
}

enum Command {
    Latest(ResultOrder),
    Find(ResultOrder, bool, Option<(ResultOrder, String)>),
    Take(ResultOrder, ResultOrder, Option<String>),
}

impl Command {
    fn visit<W: ?Sized>(&mut self, owner: &mut W, store: fn(&mut W) -> &mut Acts<W>) {
        match self {
            Self::Latest(last) => *last = (*last).max(store(owner).latest),
            Self::Find(last, redo, found) => {
                *found = store(owner)
                    .next(*last, *redo)
                    .map(|(id, words)| (id, words.to_owned()));
            }
            Self::Take(id, last, why) => *why = travel(owner, store, *id, Some(*last)),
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
    On(Encounters) => q.visit(&mut r.app.encounters, |s| &mut s.open.row_acts),
    On(Campaign) => q.visit(&mut r.app.encounters, |s| s.settings_acts()),
    On(Run) => if let Some(run) = r.app.encounters.run_mut() {
        q.visit(run, |s| &mut s.added)
    },
    On(Sessions) => q.visit(&mut r.app.sessions, |s| &mut s.acts),
    On(World) => q.visit(&mut r.app.sessions, |s| &mut s.thread_acts),
    On(Timeline) => q.visit(&mut r.app.timeline, |s| &mut s.acts),
    Trackers => q.visit(&mut r.app, |s| &mut s.tracker_events),
    Trackers => q.visit(&mut r.app.trackers, |s| &mut s.acts),
    Trackers => q.visit(&mut r.app.trackers, |s| &mut s.deleted),
    On(World) => q.visit(&mut r.app.world_page, |s| &mut s.acts),
    On(World) => q.visit(&mut r.app.world_page.reader, |s| &mut s.acts),
    On(World) => q.visit(&mut r.app.world_page.files, |s| &mut s.acts),
    On(World) => q.visit(&mut r.pages.world.threads, |s| &mut s.acts),
    Lookup => q.visit(&mut r.app.lookup, |s| &mut s.acts),
    Lookup => q.visit(&mut r.app.lookup.reader, |s| &mut s.acts),
    Board => q.visit(&mut r.pages.canvas, |s| &mut s.active.acts),
    Board => if let Some(reader) = r.pages.canvas.property_reader() {
        q.visit(reader, |s| &mut s.acts)
    },
    On(Party) => q.visit(&mut r.app.party, |s| &mut s.acts),
    On(Party) => q.visit(&mut r.app.party.by_hand, |s| &mut s.acts),
    On(Party) => q.visit(&mut r.app.party.reader.inventory, |s| &mut s.acts),
    On(Library) => q.visit(&mut r.app as &mut crate::library::World, |s| &mut s.library().0.acts),
    On(Library) => q.visit(r, |s| &mut s.pages.library.added),
    CampaignList => q.visit(&mut r.app.campaigns, |s| &mut s.acts),
    On(Settings) => q.visit(&mut r.app.campaigns, |s| &mut s.forms),
    On(Campaign) => q.visit(&mut r.app.campaigns, |s| &mut s.links),
    On(Campaign) => q.visit(&mut r.app.campaigns, |s| &mut s.packages),
    On(Campaign) => q.visit(&mut r.app.campaign_content, |s| &mut s.acts),
    On(Settings) => q.visit(&mut r.app.processing, |s| &mut s.acts),
    On(Settings) => q.visit(r, |s| &mut s.draft_review.acts),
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
            || self.app.page == Run
                && self
                    .app
                    .encounters
                    .run()
                    .is_some_and(pages::run::is_running)
            || self.app.window_dialog_open()
            || super::dialog::any_open(window, cx)
            || super::field::typing(window)
            || super::find::bar_has_keyboard(window)
            || window
                .context_stack()
                .iter()
                .any(|k| k.contains("Input") || k.contains("NoteEditor"))
        {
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
        if self.app.party.reader.inventory.writing() || self.app.campaign_content.applying() {
            return Some("The change is still being saved.".into());
        }
        let mut command = Command::Latest(ResultOrder::default());
        for (_, visit) in STORES {
            visit(self, &mut command);
        }
        let Command::Latest(last) = command else {
            unreachable!()
        };
        let entries = STORES.iter().filter_map(|(site, visit)| {
            let mut q = Command::Find(last, redo, None);
            visit(self, &mut q);
            let Command::Find(_, _, Some((id, label))) = q else {
                return None;
            };
            Some((id, label, *site, *visit))
        });
        let next = if redo {
            entries.min_by_key(|e| e.0)
        } else {
            entries.max_by_key(|e| e.0)
        };
        let verb = if redo { "redo" } else { "undo" };
        let Some((id, label, site, visit)) = next else {
            return Some(format!("Nothing more to {verb}."));
        };
        let (where_, here) = site.location(self, id);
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
            On(World) | Lookup | Board => pages::world::protect(self),
            Trackers => {
                pages::trackers::keep_place(self);
            }
            _ => {}
        }
        let mut command = Command::Take(id, last, None);
        visit(self, &mut command);
        let Command::Take(_, _, why) = command else {
            unreachable!()
        };
        why
    }
}
