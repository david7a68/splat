//! The window: the root view, its frame, its keys, and the shell around the pages.
use crate::gui::theme::TypeFace;

mod close;
mod draft_links;
mod draft_review;
mod file;
pub(crate) mod gallery;
#[cfg(test)]
pub(crate) mod harness;
#[allow(dead_code, reason = "a set of icons, not all in use")]
pub mod icons;
pub(crate) mod keys;
#[allow(dead_code, unused_imports, reason = "the gallery shows every part")]
pub mod kit;
mod links;
mod live_rolls;
pub mod pages;
mod places;
mod rail;
mod recovery;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod tests;
#[allow(dead_code, reason = "the whole token set, not all in use")]
pub mod theme;
mod touchpad;

use crate::gui::kit::{flex_row, v_flex};
use crate::lookup::Place;
use crate::state_context::StateContext;
use crate::ui_state::{MAIN_WINDOW, Store, WindowPlace, WindowState};
use crate::{CampaignTab, CloseState, Page, PageTab, SettingsTab, Splat};
pub(crate) use close::CloseReview;
use draft_review::{DiscardedDraft, DraftId};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Render, Styled, Task, TitlebarOptions, Window,
    WindowBounds, WindowOptions, actions, div, prelude::*, px, size,
};
use splat_content_ui::requests;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use theme::{M, S, colors};

actions!(
    splat,
    [
        ToggleLookup,
        ToggleNotes,
        ToggleRolls,
        ToggleTrackers,
        ToggleSessionList,
        ToggleSessionPanel,
        Dismiss,
        Save,
    ]
);

pub const WINDOW_SIZE: (f32, f32) = (1200.0, 800.0);
pub const WINDOW_MIN_SIZE: (f32, f32) = (960.0, 640.0);

/// How often the background poll looks for reported work between frames.
pub(crate) const POLL_EVERY: Duration = Duration::from_millis(50);

pub fn run() {
    run_window("Splat", "splat", window_bounds, |window, cx| {
        SplatRoot::new(Splat::default(), window, cx)
    });
}

/// The app and the kit gallery share a platform window, theme and key bindings.
fn run_window<V: Render + 'static>(
    title: &'static str,
    app_id: &'static str,
    bounds: fn(&App) -> WindowBounds,
    view: fn(&mut Window, &mut Context<V>) -> V,
) {
    gpui_platform::application().run(move |cx: &mut App| {
        init(cx);
        let options = WindowOptions {
            window_bounds: Some(bounds(cx)),
            window_min_size: Some(size(px(WINDOW_MIN_SIZE.0), px(WINDOW_MIN_SIZE.1))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            app_id: Some(app_id.to_owned()),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            let root = cx.new(|cx| view(window, cx));
            cx.new(|cx| gpui_component::Root::new(root, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("{title} could not open its window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        let closed = cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        });
        closed.detach();
    });
}

/// The window as the DM left it, while its title bar is still on a screen.
fn window_bounds(cx: &App) -> WindowBounds {
    let kept = Store::user().load().windows.remove(MAIN_WINDOW);
    let kept = kept.map(|place| {
        let width = place.width.max(WINDOW_MIN_SIZE.0);
        let height = place.height.max(WINDOW_MIN_SIZE.1);
        let origin = gpui::point(px(place.x), px(place.y));
        let bounds = Bounds::new(origin, size(px(width), px(height)));
        (bounds, place.state)
    });
    let screens = cx.displays();
    let mut screens = screens.iter().map(|display| display.bounds());
    match kept.filter(|(bounds, _)| can_restore(*bounds, &mut screens)) {
        Some((bounds, WindowState::Normal)) => WindowBounds::Windowed(bounds),
        Some((bounds, WindowState::Maximized)) => WindowBounds::Maximized(bounds),
        Some((bounds, WindowState::FullScreen)) => WindowBounds::Fullscreen(bounds),
        None => default_bounds(cx),
    }
}

fn can_restore(window: Bounds<Pixels>, mut screens: impl Iterator<Item = Bounds<Pixels>>) -> bool {
    let title = gpui::point(window.center().x, window.top());
    let below = title + gpui::point(px(0.0), px(WINDOW_MIN_SIZE.1 / 2.0));
    screens.any(|screen| screen.contains(&title) && screen.contains(&below))
}

fn default_bounds(cx: &App) -> WindowBounds {
    let size = size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1));
    WindowBounds::Windowed(Bounds::centered(None, size, cx))
}

pub fn init(cx: &mut App) {
    theme::install(cx);
    keys::bind(cx);
    cx.bind_keys(kit::markdown_source::bindings());
    cx.bind_keys(kit::find::bindings(cx));
    cx.on_window_closed(|cx, window| kit::window_closed(window, cx))
        .detach();
}

/// The root view: the app's state, and what this window keeps.
pub struct SplatRoot {
    pub app: Splat,
    pub ctx: StateContext,
    pub pages: pages::States,
    /// The keyboard is here while no control has it.
    pub focus: FocusHandle,
    pub(crate) cards: kit::link_card::Owner,
    /// The files that a partial Save and close saved, until the prompt ends.
    close_saved: Vec<String>,
    draft_review: draft_review::State,
    copied_draft: Option<kit::Copied<String>>,
    /// When a write of the window state failed, and whether it failed again since.
    state_retry: Option<(Instant, bool)>,
    pub(crate) places: crate::places::Places,
    keyboard: places::Keyboard,
    windows: BTreeMap<String, WindowPlace>,
    title: String,
    reported: Option<&'static str>,
    copied_system: Option<kit::Copied<&'static str>>,
    keys_for_note: bool,
    file_warning: Option<file::Warning>,
    #[cfg(test)]
    opened_files: Vec<String>,
    _poll: Task<()>,
    _keys: Vec<gpui::Subscription>,
    #[cfg(test)]
    pub(crate) gallery: Option<gallery::Gallery>,
    #[cfg(test)]
    pub(crate) probe_window: u64,
}

impl SplatRoot {
    pub fn new(mut app: Splat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = app.restore();
        let (ctx, cards) = (StateContext::new(), kit::link_card::Owner::default());
        let mut root = Self {
            app,
            _poll: Self::poll_between_frames(ctx.waker(), window, cx),
            _keys: Self::watch_keys(&ctx, &cards, window, cx),
            ctx,
            pages: Default::default(),
            focus: cx.focus_handle(),
            cards,
            close_saved: Vec::new(),
            draft_review: Default::default(),
            copied_draft: None,
            state_retry: None,
            places: Default::default(),
            keyboard: Default::default(),
            windows: saved.windows,
            title: String::new(),
            reported: None,
            copied_system: None,
            keys_for_note: false,
            file_warning: None,
            #[cfg(test)]
            opened_files: Vec::new(),
            #[cfg(test)]
            gallery: None,
            #[cfg(test)]
            probe_window: kit::probe::window(),
        };
        kit::edge::restore_column_widths(saved.column_widths, cx);
        window.focus(&root.focus, cx);
        root.pages.settings.focus_name = root.app.campaigns.all().is_empty()
            && (root.app.page.needs_campaign() || root.app.page == Page::Settings);
        pages::init(&mut root, window, cx);
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let close = this.update(cx, |root, cx| root.should_close(window, cx));
            close.unwrap_or(true)
        });
        root
    }

    /// The root hears Escape before any page's own binding, and takes the keyboard back when the
    /// focused element leaves the window.
    fn watch_keys(
        ctx: &StateContext,
        cards: &kit::link_card::Owner,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Subscription> {
        let lost = cx.on_focus_lost(window, |root, window, cx| window.focus(&root.focus, cx));
        let root = cx.entity().downgrade();
        let this_window = window.window_handle();
        let (ctx, cards) = (ctx.clone(), cards.clone());
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != this_window {
                return;
            }
            let key = &event.keystroke;
            // A timed result that this key starts is born now, not at the last frame.
            ctx.tick_clock();
            kit::roll_link::dismiss(&ctx, window);
            if matches!(&*key.key, "enter" | "escape") || key.modifiers.control {
                ctx.set(recovery::SUBMITTED, ());
            }
            let escape = key.key == "escape" && !key.modifiers.modified();
            // A drag ends first, then a link's card. A find bar and a link picker take their own.
            let took = kit::link_card::page_key(&cards, key, window)
                || escape
                    && (kit::drag::escape(window, cx)
                        || kit::link_card::escape(&cards, window, cx)
                        || !kit::field::clears_on_escape(window)
                            && !kit::find::bar_has_keyboard(window)
                            && !kit::note_editor::link_picker_has_keyboard(window)
                            && root
                                .update(cx, |root, cx| {
                                    cx.notify();
                                    pages::screen::take_escape(root, window, cx)
                                        || root.take_escape(window, cx)
                                })
                                .unwrap_or(false));
            if took {
                cx.stop_propagation();
            }
        });
        let activation = cx.observe_window_activation(window, |root, window, cx| {
            kit::undo_key::activation(window, cx);
            if window.is_window_active() {
                root.ctx.set(requests::WINDOW_ACTIVATED, true);
                root.ctx.request_repaint();
                cx.notify();
            } else {
                kit::markdown::select::cancel(window, cx);
            }
        });
        vec![lost, escape, activation, kit::menu::watch_keys(cx)]
    }

    /// Background work that reported a change gets its frame.
    fn poll_between_frames(
        waker: crate::state_context::Waker,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                let frame = |root: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    root.frame_logic(window, cx);
                    cx.notify();
                };
                if waker.take_due() && this.update_in(cx, frame).is_err() {
                    break;
                }
            }
        })
    }

    /// Save what can be saved now. Work that would be lost opens the close prompt.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.app.campaign_content.applying() {
            if !matches!(self.app.close_state, CloseState::AfterApply(_)) {
                self.app.close_state = CloseState::AfterApply(None);
            }
            // A stopped worker can drop its channel without a frame.
            self.ctx.request_repaint();
        } else {
            self.app.flush_for_close();
            self.checkpoint_for_close();
            if self.app.unsaved_items().is_empty() {
                return true;
            }
            if !matches!(self.app.close_state, CloseState::Prompt(_)) {
                self.close_saved.clear();
                let opening = crate::design::memo::Revised::new(()).revision();
                self.app.close_state = CloseState::Prompt(opening);
            }
        }
        kit::menu::close_open_popup(window, cx);
        cx.notify();
        false
    }

    /// The view that a Ctrl+Z belongs to: a key for another view presses no Undo of this one.
    fn undo_view(&self, window: &Window, cx: &App) -> u64 {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let app = &self.app;
        let tabs = (app.page, app.settings_tab, app.campaign_tab());
        let view = (tabs, app.campaigns.active_id(), self.modal_open(window, cx));
        BuildHasherDefault::<DefaultHasher>::default().hash_one(view)
    }

    fn undo_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if keys::is(keys::AppKey::Undo, event, cx) {
            press_undo(event, &self.focus, self.undo_view(window, cx), window, cx);
        }
    }

    pub fn modal_open(&self, window: &Window, cx: &App) -> bool {
        self.app.window_dialog_open()
            || kit::menu::any_open(window, cx)
            || kit::dialog::any_open(window, cx)
    }

    pub fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.app.page == Page::Run
            && page == Page::Encounters
            && let Some(active) = self.app.campaigns.active_campaign()
        {
            self.app.encounters.return_to(None, &active);
        }
        self.app.page = page;
        self.reported = None;
        self.copied_system = None;
        cx.notify();
    }

    /// Everything that a frame does before it draws.
    pub fn frame_logic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        let applied = app.campaign_content.tick(ctx, &app.campaigns);
        // A restart can open the Library or Copy before Packages has read its local draft.
        let pending = app
            .recovery
            .drafts_mut()
            .filter(|drafts| drafts.is_pending(splat_content::recovery::key::PACKAGE_CHOICES));
        let pending = pending.and_then(|drafts| drafts.campaign());
        let draft = app.campaign_content.selection_draft().or(pending);
        app.campaigns.set_selection_draft(draft);
        let activated = ctx.get(requests::WINDOW_ACTIVATED).is_some();
        app.poll_background(ctx);
        let modal = app.window_dialog_open();
        app.sync_party(ctx);
        app.sessions.on_page = app.page == Page::Sessions;
        app.sessions.modal = modal;
        pages::canvas::poll(self, activated);
        pages::poll(self, window, cx);
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        if app.notes_gave_way && !app.lookup.open {
            app.notes_gave_way = false;
            app.sessions.notes_come_back();
        }
        app.add_tracker_act_to_timeline();
        app.route_rolls(ctx);
        let preview = app.number_preview().map(|roll| roll.detail.as_str());
        let run = app.encounters.run().filter(|_| app.page == Page::Run);
        kit::roll_link::show(ctx, preview, run.and_then(|run| run.card_roll()));
        app.route(ctx);
        if app.follow_page_change() == Some(Page::Screen) {
            pages::screen::tiles_hidden(self);
        }
        pages::end_heading_asks(self);
        if self.close_after_apply(applied, window, cx) {
            window.remove_window();
            return;
        }
        self.poll_drafts();
        self.follow_window(window);
        self.remember(cx);
    }

    fn close_after_apply(
        &mut self,
        applied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.app.close_state, CloseState::AfterApply(_)) {
            return false;
        }
        if self.app.campaign_content.applying() {
            self.ctx.request_repaint();
            return false;
        }
        if applied {
            return CloseReview::finish_wait(self) || self.should_close(window, cx);
        }
        // Stay at the result of a write that failed.
        self.app.close_state = CloseState::Open;
        self.app.open_campaign(CampaignTab::Packages);
        cx.notify();
        false
    }

    fn follow_window(&mut self, window: &mut Window) {
        let campaigns = &self.app.campaigns;
        let active = campaigns.active_id();
        let mut all = campaigns.all().iter();
        let page = self.app.page.name();
        let title = match all.find(|campaign| Some(campaign.id) == active) {
            Some(campaign) => format!("{} · {page} — Splat", campaign.name),
            None => format!("{page} — Splat"),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        let (bounds, state) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, WindowState::Normal),
            WindowBounds::Maximized(bounds) => (bounds, WindowState::Maximized),
            WindowBounds::Fullscreen(bounds) => (bounds, WindowState::FullScreen),
        };
        let place = self.windows.entry(MAIN_WINDOW.to_owned()).or_default();
        *place = WindowPlace {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            state,
        };
    }

    /// Save what this computer remembers, when it changed and no drag still changes it.
    fn remember(&mut self, cx: &App) {
        const RETRY: Duration = Duration::from_secs(5);
        if cx.has_active_drag() {
            return;
        }
        if let Some((at, _)) = self.state_retry
            && let Some(left) = RETRY.checked_sub(at.elapsed())
        {
            self.ctx.request_repaint_after(left);
            return;
        }
        let widths = kit::edge::column_widths(cx);
        let now = self.app.ui_state_now(widths, self.windows.clone());
        if self.app.ui_store.save(&now) {
            self.state_retry = None;
        } else {
            self.state_retry = Some((Instant::now(), self.state_retry.is_some()));
            self.ctx.request_repaint_after(RETRY);
        }
    }

    /// Whether the session's notes stand beside the page. The Session page has the note itself.
    fn notes_beside(&self) -> bool {
        self.app.sessions.notes_open && self.app.page != Page::Sessions
    }

    fn lookup_beside(&self) -> bool {
        self.app.lookup.place() == Place::Panel
    }

    /// Lookup or the session's notes, beside the page.
    fn side_column(&self, window: &Window, room: Pixels) -> Option<kit::EdgeColumn> {
        let key = if self.lookup_beside() {
            kit::edge::LOOKUP
        } else if self.notes_beside() {
            kit::edge::NOTES
        } else {
            return None;
        };
        Some(self.panel_column(window, room, key))
    }

    fn panel_column(
        &self,
        window: &Window,
        room: Pixels,
        key: kit::edge::ColumnId,
    ) -> kit::EdgeColumn {
        let window = f32::from(window.viewport_size().width);
        let natural = pages::encounters::lookup_width(self, room)
            .or_else(|| pages::library::lookup_width(self, room))
            .unwrap_or_else(|| px(crate::design::side_panel_width(window)));
        let range = theme::PANEL_MIN_WIDTH..=theme::PANEL_DRAG_MAX_WIDTH;
        kit::EdgeColumn::new(key, kit::edge::Side::Right, natural, range)
            .page_keeps(theme::PANEL_LEAVES_PAGE)
    }

    /// On a wide display Lookup stays near the notebook: both side columns at their full drag
    /// range and two readable drafts between them.
    fn work_width(&self, window: &Window, cx: &App) -> Pixels {
        let room = window.viewport_size().width - self.rail_width(window, cx);
        let app = &self.app;
        let canvas = (crate::sessions::page::Panel::Canvas, true);
        let limit = pages::encounters::work_limit(self).or_else(|| {
            let beside = app.page == Page::Sessions && self.lookup_beside();
            (beside && app.sessions.gv_left_panel() != canvas).then_some(
                (theme::PANEL_DRAG_MAX_WIDTH + theme::READER_MEASURE + M + theme::L) * 2.,
            )
        });
        limit.map_or(room, |limit| room.min(limit))
    }

    /// Lookup's width, also while it is closed.
    fn lookup_width(&self, window: &Window, cx: &App) -> Pixels {
        let room = self.work_width(window, cx);
        let column = self.panel_column(window, room, kit::edge::LOOKUP);
        column.width(room, cx)
    }

    pub fn rail_width(&self, window: &Window, cx: &App) -> Pixels {
        rail::width(window, cx)
    }

    pub fn side_width(&self, window: &Window, cx: &App) -> Option<Pixels> {
        let room = self.work_width(window, cx);
        let column = self.side_column(window, room)?;
        Some(column.width(room, cx))
    }

    /// The width that a page lays out by.
    pub fn page_width(&self, window: &Window, cx: &App) -> Pixels {
        self.work_width(window, cx) - self.side_width(window, cx).unwrap_or_default() - M * 2.0
    }

    /// Ctrl+K goes to an open Lookup, and closes it from inside.
    fn toggle_lookup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        if self.app.lookup.open
            && self.lookup_beside()
            && !pages::lookup::has_keyboard(self, window, cx)
        {
            self.app.lookup.take_keyboard();
            cx.notify();
            return;
        }
        self.lookup_key(window, cx);
    }

    /// A Lookup tile on the grid shown takes the keyboard in place of the side panel.
    pub(crate) fn lookup_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !pages::screen::lookup_take_keyboard(self, window, cx) {
            self.place_lookup(window, cx);
            self.app.toggle_lookup();
        }
        cx.notify();
    }

    fn place_lookup(&mut self, window: &Window, cx: &App) {
        let host = pages::screen::lookup_host(self, window, cx);
        self.app.lookup.set_host(host);
    }

    fn notes_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        if self.app.campaigns.active_id().is_none() {
            self.app.lookup.close();
            self.show_page(Page::Sessions, cx);
            if self.app.campaigns.all().is_empty() {
                self.app.campaigns.focus_add();
            } else {
                kit::menu::open_popup("active-campaign", window, cx);
            }
            return;
        }
        let was = self.app.sessions.notes_open;
        self.app.toggle_notes();
        if self.app.page == Page::Screen && was != self.app.sessions.notes_open {
            if was {
                self.return_from_notes(window, cx);
            } else {
                self.pages.sessions.planner.notes_origin = window.focused(cx);
            }
        }
        cx.notify();
    }

    fn return_from_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(origin) = self.pages.sessions.planner.notes_origin.take() {
            window.focus(&origin, cx);
        }
    }

    fn trackers_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modal_open(window, cx) {
            self.place_lookup(window, cx);
            pages::trackers::toggle(self);
            cx.notify();
        }
    }

    fn session_key(&mut self, list: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.page != Page::Sessions || self.modal_open(window, cx) {
            return;
        }
        let sessions = &mut self.app.sessions;
        if list && sessions.list_toggle_key() {
            sessions.toggle_list();
        } else if !list && sessions.panel_available() {
            sessions.gv_toggle_panel();
        }
        cx.notify();
    }

    /// Ctrl+S saves where the keyboard is, side panels before the page.
    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        self.pages.save = pages::save::Focus::read(self, window, cx);
        if matches!(self.pages.save, pages::save::Focus::SessionNote) {
            self.app.sessions.gv_save_note();
        } else if !pages::screen::save_key(self, window, cx)
            && !pages::canvas::save_key(self, window, cx)
            && !pages::world::reader::text_save_key(self, window, cx)
            && !pages::world::reader::lookup_save_key(self, window, cx)
            && self.pages.save.on_page()
        {
            pages::save_key(self, cx);
        }
        cx.notify();
    }

    /// A raised layer first, then the active edit (which the focused view's own listener ends,
    /// so this returns false), then the side panel.
    fn take_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if kit::field::clears_on_escape(window) {
            return false;
        }
        if kit::menu::escape_open_popup(window, cx) || kit::dialog::escape_open_dialog(window, cx) {
            cx.notify();
            return true;
        }
        if self.app.window_dialog_open() {
            return true;
        }
        let stack = window.context_stack();
        let note = stack.iter().find(|ctx| ctx.contains("NoteEditor"));
        let edits = match note.map(|ctx| ctx.contains("NoteEscaped")) {
            Some(left) => !left,
            None => self.page_field_beside_panel(window, cx),
        };
        if edits {
            return false;
        }
        let run = self
            .app
            .encounters
            .run()
            .filter(|_| self.app.page == Page::Run);
        if self.notes_beside() && !run.is_some_and(|run| run.footer_step_open()) {
            self.app.sessions.notes_open = false;
            self.return_from_notes(window, cx);
            cx.notify();
            return true;
        }
        let app = &mut self.app;
        if app.page == Page::Sessions && pages::sessions::editing_field(window) {
            return false;
        }
        let here = crate::trackers::view::AskedIn::Trackers;
        let trackers = app.lookup.on_trackers();
        let edits = !trackers && app.lookup.reader.takes_escape();
        let place = app.lookup.place();
        if trackers && app.trackers.asking(&here).is_some() {
            app.trackers.end_asking(&here, false);
        } else if !trackers && app.lookup.drawn() && !app.lookup.reader.link_choices().is_empty() {
            app.lookup.reader.drop_choice();
        } else if place == Place::Tile && app.lookup.cancel_accept() {
        } else if place == Place::Panel
            && !edits
            && !(app.page == Page::Library && app.library.form_open())
        {
            app.lookup.close();
        } else {
            return app.page == Page::Party && !edits && pages::party::escape(self, window, cx);
        }
        cx.notify();
        true
    }

    fn page_field_beside_panel(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            && kit::field::typing(window)
            && (self.notes_beside() || self.lookup_beside())
    }

    /// The one focusable wrapper around the page shown. The page's keys hang on it.
    fn page_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (content, keyed) = self.page(window, cx);
        let mut area = div()
            .id("page-area")
            .track_focus(&self.focus)
            .relative()
            .child(kit::find::page_region())
            .flex_1()
            .min_w_0()
            .h_full()
            .px(M)
            .py(S);
        if keyed {
            area = pages::keys(self, area, cx);
        }
        // Beside the Notes panel, composed text goes to the note, as typed words do.
        let text = pages::sessions::note::page_text(self).map(|text| {
            let (focus, root) = (self.focus.clone(), cx.entity().downgrade());
            let input = move |_, _, window: &mut Window, cx: &mut App| {
                pages::sessions::note::text_input(&root, text, &focus, window, cx);
            };
            gpui::canvas(|_, _, _| {}, input).absolute().size_0()
        });
        area.children(text).child(content).into_any_element()
    }

    /// The page, and whether it is the page itself, whose keys the page area takes.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, bool) {
        #[cfg(test)]
        if self.gallery.is_some() {
            return (gallery::render(self, window, cx).into_any_element(), false);
        }
        #[cfg(test)]
        if let Some(preview) = pages::reader::render_preview(self, window, cx) {
            return (preview, false);
        }
        match self.app.content_page() {
            None => (self.no_campaign(cx), false),
            Some(Page::Settings) => (self.settings_page(window, cx), true),
            Some(Page::Campaign) => (self.campaign_page(window, cx), true),
            Some(_) => (pages::render_page(self, window, cx), true),
        }
    }

    fn add_campaign_in_settings(&mut self, cx: &mut Context<Self>) {
        self.app.campaigns.focus_add();
        self.app.settings_tab = SettingsTab::Account;
        self.show_page(Page::Settings, cx);
    }

    fn no_campaign(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.app.page;
        let library = kit::Button::quiet("no-campaign-library", "Open the Library")
            .icon(icons::LIBRARY)
            .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Library, cx)));
        let (title, then, action) = if self.app.campaigns.all().is_empty() {
            let alone = self.app.settings.account() == crate::settings::Account::NotConnected;
            let connect = alone.then(|| {
                kit::Button::quiet("no-campaign-connect", "Connect to D&D Beyond")
                    .opens_form()
                    .on_click(cx.listener(|root, _, window, cx| root.open_account(window, cx)))
            });
            let form = v_flex()
                .w_full()
                .gap(theme::L)
                .child(pages::settings::render_add_campaign_form(self, cx))
                .child(kit::empty::steps([library].into_iter().chain(connect)));
            (
                "No campaign yet",
                "Splat keeps a campaign in a folder of Markdown notes. You can edit them in any editor too, and the Library works without one.",
                form.into_any_element(),
            )
        } else {
            let label = self.app.campaigns.switcher_label().to_owned();
            let open = kit::Button::primary("no-campaign-action", label)
                .on_click(|_, window, cx| kit::menu::open_popup("active-campaign", window, cx));
            (
                "No campaign open",
                "Choose one of your campaigns to work in. The Library works without one.",
                kit::empty::steps([open, library]).into_any_element(),
            )
        };
        let empty = pages::page_empty(page, icons::CAMPAIGN, title, Some(then), action);
        v_flex()
            .size_full()
            .child(kit::page_header(page.name(), None, Vec::new()))
            .child(empty)
            .into_any_element()
    }

    pub(crate) fn open_account(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.app.settings_tab = SettingsTab::Account;
        pages::settings::open_connect(self);
        self.show_page(Page::Settings, cx);
    }

    fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.app.settings_tab;
        let (body, reload) = match tab {
            SettingsTab::Recording => (pages::settings::render_recording(self, window, cx), None),
            SettingsTab::Account => (
                pages::settings::render_account(self, window, cx),
                pages::settings::campaign_list::reload(self, cx),
            ),
        };
        let header = vec![pages::settings::preferences(cx).into()];
        let header = kit::title::with_reload("Settings", None, header, reload);
        let tabs = SettingsTab::ALL.map(PageTab::Settings);
        tabbed(
            "settings-tabs",
            header,
            tabs,
            PageTab::Settings(tab),
            body,
            cx,
        )
    }

    fn touchpad_control(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::touchpad::TouchpadSpeed;
        let speed = Some(self.app.touchpad_speed);
        let name = "Scrolling speed";
        let choice = kit::Dropdown::keyed("touchpad-speed", name, TouchpadSpeed::ALL, speed)
            .width(theme::CONTROL_HEIGHT * 4.0)
            .on_select(kit::on_edit(cx, |root, speed: &TouchpadSpeed| {
                root.app.touchpad_speed = *speed;
            }));
        let rows = (1..=50).map(|n| kit::secondary_text(format!("Sample row {n}")).py(theme::XS));
        let sample = kit::scroll::scroll_column("touchpad-sample-list", v_flex().children(rows));
        let sample = div().h(theme::CONTROL_HEIGHT * 6.0).child(sample);
        let help = format!(
            "{} Try it as you scroll. Mouse wheels keep their speed.",
            kit::APPLIES_AT_ONCE
        );
        v_flex()
            .child(kit::field(name, Some(help.into()), None, choice))
            .child(kit::rule())
            .child(kit::target(sample, "Touchpad sample"))
            .max_w(theme::READER_MEASURE)
            .into_any_element()
    }

    fn campaign_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = kit::Button::quiet("campaign-entries", "Open campaign entries")
            .icon(icons::DOCUMENT)
            .hint("This campaign’s own entries, in the Library")
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.library.show_campaign_entries();
                root.show_page(Page::Library, cx);
            }));
        let mut actions = vec![entries.into()];
        let tab = self.app.campaign_tab();
        let (body, reload) = match tab {
            CampaignTab::Packages => {
                let page = pages::campaigns::render_packages(self, window, cx);
                let context = self.app.campaign_content.context();
                actions.push(kit::secondary_text(context).into());
                page
            }
            CampaignTab::RunSettings => (
                pages::campaigns::render_run_settings(self, window, cx),
                None,
            ),
            CampaignTab::Link => (pages::campaigns::render_link(self, window, cx), None),
        };
        let header = kit::title::with_reload("Campaign", None, actions, reload);
        let tabs = CampaignTab::ALL.map(PageTab::Campaign);
        tabbed(
            "campaign-tabs",
            header,
            tabs,
            PageTab::Campaign(tab),
            body,
            cx,
        )
    }

    /// The Lookup or Notes panel, and the note that words typed on the page go to.
    fn side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (side, text) = if self.lookup_beside() {
            (Some(pages::lookup::render_panel(self, window, cx)), None)
        } else if self.notes_beside() {
            let (panel, text) = pages::sessions::render_notes_panel(self, window, cx);
            (Some(panel), text)
        } else {
            (None, None)
        };
        pages::sessions::note::set_page_text(self, text);
        side
    }

    fn dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let copy = self.app.copy_dialog.is_some();
        let dialogs = [
            pages::trackers::history::dialog(self, window, cx),
            pages::screen::placement::dialog(self, window, cx),
            pages::sessions::recording_preview(self, window, cx),
            self.review_dialog(window, cx),
            copy.then(|| pages::library::render_copy_dialog(self, window, cx)),
            match self.app.close_state {
                CloseState::AfterApply(_) => Some(close::waiting(window, cx)),
                CloseState::Prompt(_) => Some(close::prompt(self, window, cx)),
                CloseState::Open => None,
            },
        ];
        dialogs.into_iter().flatten().collect()
    }
}

fn tabbed<const N: usize>(
    id: &'static str,
    header: impl IntoElement,
    tabs: [PageTab; N],
    shown: PageTab,
    body: AnyElement,
    cx: &Context<SplatRoot>,
) -> AnyElement {
    let at = tabs.iter().position(|tab| *tab == shown).unwrap_or(0);
    let row = kit::Segmented::new(id, tabs.map(PageTab::label), at).on_select(kit::on_edit(
        cx,
        move |root: &mut SplatRoot, at: &usize| {
            root.app.open_tab(tabs[*at]);
        },
    ));
    kit::tabs::scope(v_flex(), id)
        .size_full()
        .child(header)
        .child(row)
        .child(kit::rule())
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

fn press_undo(
    event: &KeyDownEvent,
    focus: &FocusHandle,
    view: u64,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(press) = kit::undo_key::key_down(event, focus, view, window, cx) {
        cx.stop_propagation();
        if let Some(press) = press {
            window.defer(cx, move |window, cx| press(window, cx));
        }
    }
}

fn begin_kit_frame(cards: &kit::link_card::Owner, window: &mut Window, cx: &mut App) {
    kit::layer::begin_frame(window, cx);
    kit::markdown::select::begin_frame(window, cx);
    kit::tabs::begin_frame(window, cx);
    kit::menu::begin_frame(window, cx);
    kit::link_card::begin_frame(cards, window, cx);
}

fn window_surface() -> gpui::Div {
    let normal = (gpui::FontWeight::NORMAL, gpui::FontStyle::Normal);
    div()
        .capture_any_mouse_down(|_, window, cx| kit::pane_step::before_press(window, cx))
        .relative()
        .size_full()
        .bg(colors().page)
        .text_color(colors().text)
        .font(theme::font(theme::family::UI, normal.0, normal.1))
        .text_size(theme::Type::Body.size_px())
}

impl Render for SplatRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        kit::probe::clear(self.probe_window);
        begin_kit_frame(&self.cards, window, cx);
        self.frame_logic(window, cx);
        kit::spelling::poll(self, window, cx);
        if let Some(notice) = self.app.trackers.wants_notice.take() {
            pages::trackers::show(self, Some(notice));
        }
        self.place_lookup(window, cx);
        places::keyboard(self, window, cx);
        kit::focus::note_focus(window, cx);
        #[cfg(test)]
        harness::drew_frame(self.app.lookup.index().map(|index| index.generation()));
        self.app.begin_draw();
        kit::find::begin_frame(window, cx);
        kit::undo_key::begin_frame(self.undo_view(window, cx), window, cx);
        pages::screen::begin_results(self);
        let c = colors();
        let inert = self.app.window_dialog_open();
        let strip = pages::run::strip_height(self);
        let strip = strip.map(|height| pages::run::render_strip(self, height, window, cx));
        let party_bar = pages::party::render_bar(self, window, cx);
        pages::sessions::prepare_banner(self);
        let room = self.work_width(window, cx);
        let column = self.side_column(window, room);
        let side = self.side_panel(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        self.pages.save = pages::save::Focus::read(self, window, cx);
        let page = self.page_area(window, cx);
        let side = side.zip(column).map(|(side, column)| {
            let side = div()
                .size_full()
                .border_l(theme::HAIRLINE_WIDTH)
                .border_color(c.hairline)
                .child(side);
            column.render(room, side, window, cx)
        });
        let row = flex_row().flex_1().min_h_0().max_w(room);
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(c.page)
            .children(strip)
            .child(row.child(page).children(side))
            .children(party_bar)
            .children(pages::screen::pin_footer(self, window, cx))
            .children(self.file_notice(cx))
            .children(pages::sessions::render_banner(self, window, cx));
        places::observe(self);
        self.expire_draft_results();
        let rail = rail::render(self, window, cx);
        let rail = rail.when(inert, |rail| rail.opacity(0.6));
        let rail = rail::column(window).render(window.viewport_size().width, rail, window, cx);
        links::saved_name(self, window, cx);
        let dialogs = self.dialogs(window, cx);
        self.listeners(window_surface().id("splat-root"), window, cx)
            .flex()
            .flex_row()
            // First, so a touchpad's scroll has its speed before anything sees it.
            .child(touchpad::listener(self.app.touchpad_speed))
            .child(clock_on_press(self.ctx.clone()))
            .child(rail)
            .child(main)
            .children(keys::layer(self, window, cx))
            .children(live_rolls::layer(self, window, cx))
            .children(dialogs)
            .child(kit::undo_key::end_frame(self.focus.clone()))
            .child(kit::markdown::select::end_frame(self.focus.clone()))
    }
}

type Surface = gpui::Stateful<gpui::Div>;

impl SplatRoot {
    fn listeners(&self, surface: Surface, window: &Window, cx: &mut Context<Self>) -> Surface {
        let (cards, ctx, on_release) = (self.cards.clone(), self.ctx.clone(), self.ctx.clone());
        let alt = window.modifiers().alt;
        let surface = surface
            .key_context("SplatRoot")
            .capture_any_mouse_down(move |event, window, cx| {
                kit::roll_link::dismiss(&ctx, window);
                kit::link_card::pressed(&cards, window, cx);
                if kit::menu::press_outside(event.position, event.button, window, cx) {
                    cx.stop_propagation();
                }
            })
            // A press that no control took gives the keyboard to the page.
            .on_any_mouse_down(cx.listener(|root, _, window, cx| {
                if !window.default_prevented() {
                    window.focus(&root.focus, cx);
                    window.prevent_default();
                }
            }))
            // GPUI calls the first key listener of a path once even after an interceptor stopped
            // the key. This empty one takes that call in place of a part's own.
            .capture_key_down(|_, _, _| {})
            .capture_key_down(cx.listener(|root, event, window, cx| {
                if root.app.page == Page::Sessions {
                    pages::sessions::navigate(root, event, window, cx);
                }
            }))
            // Space or Enter coming up presses a focused button.
            .capture_key_up(move |event, window, _| {
                on_release.tick_clock();
                if matches!(&*event.keystroke.key, "space" | "enter") && !kit::field::typing(window)
                {
                    on_release.set(recovery::SUBMITTED, ());
                }
            })
            .on_action(cx.listener(|root, file: &kit::OpenFile, _, cx| root.open_file(file, cx)))
            .on_action(cx.listener(|root, _: &ToggleLookup, window, cx| {
                root.toggle_lookup(window, cx);
            }))
            .on_action(cx.listener(|root, _: &ToggleNotes, window, cx| root.notes_key(window, cx)))
            .on_action(cx.listener(|root, _: &ToggleTrackers, window, cx| {
                root.trackers_key(window, cx);
            }))
            .on_action(cx.listener(|root, _: &ToggleSessionList, window, cx| {
                root.session_key(true, window, cx);
            }))
            .on_action(cx.listener(|root, _: &ToggleSessionPanel, window, cx| {
                root.session_key(false, window, cx);
            }))
            .on_action(cx.listener(|root, _: &ToggleRolls, window, cx| {
                live_rolls::toggle(root, window, cx);
            }))
            .on_action(cx.listener(|root, _: &Dismiss, window, cx| {
                if !root.take_escape(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(Self::save))
            .on_action(kit::markdown::select::copy)
            // Ctrl+F that no note or reader on the keyboard's path took.
            .on_action(cx.listener(|root, _: &kit::find::Find, window, cx| {
                let side = root.pages.lookup.panel_focus.clone();
                if !kit::find::fallback(&root.focus, side.as_ref(), window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(pages::lookup::back))
            .on_action(cx.listener(pages::lookup::forward));
        places::listeners(keys::listeners(surface, cx), cx)
            .on_key_down(cx.listener(pages::screen::key_down))
            .when(self.app.page == Page::Screen, |root| {
                root.on_modifiers_changed(move |event, window, _| {
                    if event.modifiers.alt != alt {
                        window.refresh();
                    }
                })
            })
            // A field with no Escape of its own gives the keyboard to the page. The next Escape
            // can then close the panel.
            .on_key_down(cx.listener(|root, event, window, cx| {
                let note = |ctx: &gpui::KeyContext| ctx.contains("NoteEditor");
                if keys::is(keys::AppKey::Escape, event, cx)
                    && root.page_field_beside_panel(window, cx)
                    && !window.context_stack().iter().any(note)
                {
                    window.focus(&root.focus, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_down(pages::run::key_listener(cx, pages::run::KeySource::Beside))
            .on_key_down(cx.listener(Self::undo_key))
            .capture_key_up(|event, window, cx| kit::undo_key::key_up(event, window, cx))
    }
}

/// A press can come long after the last frame. The frame clock moves to it, so a timed result
/// that the press starts is not born old.
fn clock_on_press(ctx: StateContext) -> impl IntoElement {
    let listen = move |_, _, window: &mut Window, _: &mut App| {
        let down = ctx.clone();
        window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, _| {
            if phase == gpui::DispatchPhase::Capture {
                down.tick_clock();
            }
        });
        window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, _| {
            if phase == gpui::DispatchPhase::Capture {
                ctx.tick_clock();
                ctx.set(recovery::SUBMITTED, ());
            }
        });
    };
    gpui::canvas(|_, _, _| {}, listen).absolute().size_0()
}
