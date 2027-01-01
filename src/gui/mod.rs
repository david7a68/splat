//! The window: the root view, its frame, its keys, and the shell around the pages.
use crate::gui::theme::TypeFace;

mod close;
mod draft_review;
mod file;
pub(crate) mod gallery;
#[cfg(test)]
pub(crate) mod harness;
pub use splat_gui_kit::gui::{Save, icons, theme};
pub(crate) mod keys;
#[allow(dead_code, reason = "the gallery shows every part")]
#[path = "kit/shell.rs"]
pub mod kit;
mod links;
mod live_rolls;
#[cfg(test)]
mod motion_tests;
pub mod pages;
mod places;
mod rail;
mod recovery;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod tests;
mod touchpad;

use crate::gui::kit::{flex_row, v_flex};
use crate::lookup::{Place, Showing};
use crate::state_context::StateContext;
use crate::ui_state::{Store, WindowPlace, WindowState};
use crate::{CampaignTab, CloseState, Page, PageTab, SettingsTab, Splat};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Styled, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, div, prelude::*, px, size,
};
use splat_content_ui::requests;
use std::time::{Duration, Instant};
use theme::{M, S, colors};

actions!(splat, [ToggleLookup, LookUpSelection, Dismiss]);

/// Look these words up.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = splat, no_json)]
pub struct LookUp(pub gpui::SharedString);

/// Show or hide the session list, else the session's side panel.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = splat, no_json)]
pub struct ToggleSessionPane {
    pub list: bool,
}

pub const WINDOW_SIZE: (f32, f32) = (1200.0, 800.0);
pub const WINDOW_MIN_SIZE: (f32, f32) = (960.0, 640.0);

pub(crate) const POLL_EVERY: Duration = Duration::from_millis(50);

pub fn run() {
    run_window("Splat", "splat", window_bounds, |window, cx| {
        SplatRoot::new(Splat::default(), window, cx)
    });
}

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
    let kept = Store::user().load().window;
    let kept = kept.map(|place| {
        let width = place.width.max(WINDOW_MIN_SIZE.0);
        let height = place.height.max(WINDOW_MIN_SIZE.1);
        let origin = gpui::point(px(place.x), px(place.y));
        let bounds = Bounds::new(origin, size(px(width), px(height)));
        (bounds, place.state)
    });
    let screens = cx.displays();
    let screens = screens.iter().map(|display| display.bounds());
    match kept.filter(|(bounds, _)| can_restore(*bounds, screens.clone())) {
        Some((bounds, WindowState::Normal)) => WindowBounds::Windowed(bounds),
        Some((bounds, WindowState::Maximized)) => WindowBounds::Maximized(bounds),
        Some((bounds, WindowState::FullScreen)) => WindowBounds::Fullscreen(bounds),
        None => default_bounds(cx),
    }
}

/// The title bar and room to work must be on the screens. A window can straddle two of them.
fn can_restore(window: Bounds<Pixels>, screens: impl Iterator<Item = Bounds<Pixels>>) -> bool {
    let parts = screens.map(|screen| window.intersect(&screen));
    let room = |part: &Bounds<Pixels>| {
        part.top() == window.top() && part.size.height >= px(WINDOW_MIN_SIZE.1)
    };
    let mut parts: Vec<_> = parts.filter(room).collect();
    // Two screens can show the same picture.
    parts.dedup();
    let width = parts.iter().map(|part| part.size.width.max(px(0.)));
    width.fold(px(0.), |sum, part| sum + part) >= px(WINDOW_MIN_SIZE.0)
}

fn default_bounds(cx: &App) -> WindowBounds {
    let size = size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1));
    WindowBounds::Windowed(Bounds::centered(None, size, cx))
}

pub fn init(cx: &mut App) {
    theme::install(cx);
    kit::motion::ask_system(cx);
    keys::bind(cx);
    cx.bind_keys(kit::markdown_source::bindings());
    cx.bind_keys(kit::find::bindings(cx));
    cx.on_window_closed(|cx, window| kit::layer::forget(window, cx))
        .detach();
}

pub struct SplatRoot {
    pub(crate) app: Splat,
    pub ctx: StateContext,
    pub pages: pages::States,
    pub focus: FocusHandle,
    draft_review: draft_review::State,
    undo: kit::undo_key::Keys,
    /// The path or the details that a Copy button of the shell put on the clipboard.
    copied: Option<kit::Copied<String>>,
    /// When a write of the window state failed.
    state_retry: Option<Instant>,
    pub(crate) places: crate::places::Places,
    keyboard: places::Keyboard,
    window: Option<WindowPlace>,
    title: String,
    keys: keys::Panel,
    /// The text size that the window draws.
    text_size: Option<crate::text_size::TextSize>,
    /// The place whose Report a problem the DM pressed last.
    reported: Option<&'static str>,
    /// The address that the press shows scrolls into view once.
    reveal_report: std::cell::Cell<bool>,
    file_warning: Option<file::Warning>,
    deleting_note: Option<file::PendingDelete>,
    image_warnings: Vec<links::ImageWarning>,
    #[cfg(test)]
    opened_files: Vec<String>,
    _poll: Task<()>,
    _searches: Task<()>,
    _keys: Vec<gpui::Subscription>,
    #[cfg(test)]
    pub(crate) gallery: Option<gallery::Gallery>,
    #[cfg(test)]
    pub(crate) probe_window: u64,
}

impl SplatRoot {
    pub(crate) fn new(mut app: Splat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = app.restore();
        let ctx = StateContext::new();
        let mut root = Self {
            app,
            _poll: Self::poll_between_frames(ctx.waker(), window, cx),
            _searches: Self::follow_searches(&ctx, window, cx),
            _keys: Self::watch_keys(&ctx, window, cx),
            ctx,
            pages: Default::default(),
            focus: cx.focus_handle(),
            draft_review: Default::default(),
            undo: Default::default(),
            copied: None,
            state_retry: None,
            places: crate::places::Places::from(saved.last_places),
            keyboard: Default::default(),
            window: saved.window,
            title: String::new(),
            keys: Default::default(),
            text_size: None,
            reported: None,
            reveal_report: Default::default(),
            file_warning: None,
            deleting_note: None,
            image_warnings: Vec::new(),
            #[cfg(test)]
            opened_files: Vec::new(),
            #[cfg(test)]
            gallery: None,
            #[cfg(test)]
            probe_window: kit::probe::window(),
        };
        kit::edge::restore_column_widths(saved.column_widths, cx);
        kit::motion::less(root.app.less_motion, cx);
        window.focus(&root.focus, cx);
        root.app.campaigns.focus_name = root.app.campaigns.all().is_empty()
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Subscription> {
        let lost = cx.on_focus_lost(window, |root, window, cx| {
            pages::sessions::note::leave_page_text(root);
            let part = window.focus_lost_restore_target(cx);
            // The canvas chooses the object that takes the keyboard on the board.
            let board = pages::canvas::board_focus(root);
            let on_board = |at: &gpui::FocusHandle| {
                let board = board.as_ref();
                board.is_some_and(|board| board.contains(at, window))
            };
            // The keys of a fight are the page's: a button would take Enter from an armed attack.
            let of_fight = root.app.page == Page::Run && part.as_ref() == Some(&root.focus);
            let form = kit::pane_step::back(window, cx).or_else(|| {
                let opener = kit::pane_step::before_form(part.is_none(), window, cx);
                let own = of_fight || part.as_ref().is_some_and(on_board);
                opener.filter(|opener| !own && !on_board(opener))
            });
            let keeps = form
                .or_else(|| pages::lookup::keeps_lost_focus(root, window, cx))
                .or_else(|| board.clone())
                .or_else(|| {
                    let part = part?;
                    let held = match part == root.focus {
                        _ if of_fight => None,
                        true => kit::pane_step::before_lost(&part, window, cx),
                        false => kit::pane_step::before_act(&part, window, cx),
                    };
                    held.or(Some(part))
                })
                .or_else(|| pages::screen::last_tile(root));
            let to = keeps.unwrap_or_else(|| root.focus.clone());
            kit::menu::take_lost_focus(&to, window, cx);
        });
        let root = cx.entity().downgrade();
        let this_window = window.window_handle();
        let ctx = ctx.clone();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != this_window {
                return;
            }
            let key = &event.keystroke;
            if kit::key_table::waiting(key, window, cx) {
                return cx.stop_propagation();
            }
            keys::hold_panel_toggle(key, window, cx);
            kit::pane_step::before_key(key, window, cx);
            kit::results::input(kit::results::Input::Key, window, cx);
            let _ = root.update(cx, |root, cx| {
                pages::run::note_keyboard(root, window, cx);
                root.places.pressed(kit::KeyList::moving(key));
                pages::canvas::note_input(root, None);
            });
            if key.key != "z" || !key.modifiers.secondary(cx) || key.modifiers.alt {
                let can_act = !kit::field::moves_caret(key, window);
                let _ = root.update(cx, |root, cx| root.cancel_undo(can_act, cx));
            }
            // A timed result that this key starts is born now, not at the last frame.
            ctx.tick_clock();
            kit::roll_link::dismiss(&ctx, window);
            kit::roll_link::leave_place(&ctx, window, cx);
            if matches!(&*key.key, "enter" | "escape") || key.modifiers.control {
                ctx.set(recovery::SUBMITTED, ());
            }
            let escape = key.key == "escape" && !key.modifiers.modified();
            if escape && kit::field::composing(window) {
                return;
            }
            // A drag ends first, then a link's card. A find bar and a link picker take their own.
            let took = kit::link_card::page_key(key, window, cx)
                || escape
                    && (cx.stop_active_drag(window)
                        || kit::link_card::escape(window, cx)
                        || !kit::field::keeps_escape(window)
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
            } else {
                kit::link_card::key_pressed(window, cx);
            }
        });
        let activation = cx.observe_window_activation(window, |root, window, cx| {
            if window.is_window_active() {
                root.ctx.set(requests::WINDOW_ACTIVATED, true);
                root.ctx.request_repaint();
                cx.notify();
            } else {
                root.undo = Default::default();
                kit::key_table::deactivate(window, cx);
                kit::markdown::select::cancel(window, cx);
            }
        });
        vec![lost, escape, activation, kit::menu::watch_keys(cx)]
    }

    /// A search can finish between the last keystroke and the next timer tick.
    /// Leave other deadlines for the timer. Rendering collects the answers.
    fn follow_searches(ctx: &StateContext, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        let answers = ctx.watch_searches();
        cx.spawn_in(window, async move |this, cx| {
            while answers.recv().await.is_ok() {
                let redraw = |root: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    let app = &root.app;
                    let lookup = app.lookup.drawn()
                        && !app.lookup.on_trackers()
                        && app.lookup.search_pending();
                    let library = app.page == Page::Library && app.library.searching_bodies();
                    if lookup || library {
                        cx.notify();
                    }
                };
                if this.update_in(cx, redraw).is_err() {
                    break;
                }
            }
        })
    }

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
        if self.app.writes_campaign() {
            if !matches!(self.app.close_state, CloseState::AfterApply(_)) {
                self.app.close_state = CloseState::AfterApply(Vec::new());
            }
            // A stopped worker can drop its channel without a frame.
            self.ctx.request_repaint();
        } else {
            self.app.save_texts();
            self.checkpoint_for_close();
            if self.unsaved_items().is_empty() {
                self.app.world_page.rest_scroll();
                self.remember(cx);
                return true;
            }
            if !matches!(self.app.close_state, CloseState::Prompt(_)) {
                self.app.close_state = CloseState::Prompt(Vec::new());
            }
        }
        kit::menu::close_open_popup(window, cx);
        cx.notify();
        false
    }

    pub fn modal_open(&self, window: &Window, cx: &App) -> bool {
        self.app.window_dialog_open()
            || kit::menu::any_open(window, cx)
            || kit::dialog::any_open(window, cx)
    }

    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.app.page == Page::Run && page == Page::Encounters {
            self.app.encounters.return_to(None);
        }
        pages::sessions::note::leave_page_text(self);
        self.app.page = page;
        self.copied = None;
        self.reported = None;
        cx.notify();
    }

    /// The DM left a form and it made nothing: back to the page that asked for it, if another did.
    pub(crate) fn back_from_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, from)) = self.app.form_from.take() {
            window.focus(&self.focus, cx);
            self.show_page(from, cx);
        }
    }

    /// The DM asks for a page in the rail or with its key. `Session` is the note, not Templates.
    pub(crate) fn asked(&mut self, page: Page) -> Page {
        if page == Page::Sessions {
            self.app.sessions.gv_show_notes();
            self.keyboard.opens_again();
        }
        page
    }

    pub fn frame_logic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Self { app, ctx, .. } = self;
        ctx.tick_clock();
        let applied = app.campaign_content.tick(ctx, &app.campaigns);
        let activated = ctx.get(requests::WINDOW_ACTIVATED).is_some();
        app.poll_background(ctx);
        let modal = app.window_dialog_open();
        app.sync_party(ctx);
        app.sessions.set_on_page(app.page == Page::Sessions);
        app.sessions.modal = modal;
        pages::canvas::poll(self, activated);
        pages::poll(self, window, cx);
        let Self { app, ctx, .. } = self;
        ctx.tick_clock();
        if let Some(ticket) = app.add_tracker_act_to_timeline() {
            let show = kit::acts::control("tracker-events", "Show event", ticket);
            kit::pane_step::request(show.into(), window, cx);
        }
        app.route_rolls(ctx);
        let rolled = app.number_preview().cloned();
        let run = app.encounters.run().filter(|_| app.page == Page::Run);
        kit::roll_link::show(
            ctx,
            rolled,
            run.and_then(|run| run.card_roll()),
            run.map(|run| kit::roll_link::Fight {
                owner: run.roll_owner(),
                running: pages::run::is_running(run),
            }),
            window,
            cx,
        );
        app.route(ctx);
        pages::canvas::open_asked(self);
        let Self { app, .. } = self;
        if !app.lookup.on_trackers() {
            // An amount that nobody sees would hold the number keys.
            app.trackers.leave_trackers();
        }
        if app.follow_page_change() == Some(Page::Screen) {
            pages::screen::tiles_hidden(self);
        }
        pages::screen::notes_give_way(self, window, cx);
        pages::end_heading_asks(self);
        if self.close_after_wait(applied, window, cx) {
            window.remove_window();
            return;
        }
        self.poll_drafts();
        self.follow_window(window);
        self.show_text_size(window, cx);
        self.remember(cx);
    }

    fn close_after_wait(
        &mut self,
        applied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let CloseState::AfterKeys(asked) = &mut self.app.close_state {
            if self.app.processing.changing_keys() {
                self.ctx.request_repaint();
                return false;
            }
            let mut saved = std::mem::take(asked);
            let left = self.app.processing.unsaved_keys();
            saved.retain(|name| !left.contains(name));
            self.app.close_state = CloseState::Open;
            let closes = self.should_close(window, cx);
            if let CloseState::Prompt(names) = &mut self.app.close_state {
                *names = saved;
            }
            return closes;
        }
        let CloseState::AfterApply(accepted) = &self.app.close_state else {
            return false;
        };
        if self.app.writes_campaign() {
            self.ctx.request_repaint();
            return false;
        }
        let accepted = accepted.clone();
        self.app.close_state = CloseState::Open;
        let used = self.app.sessions.used_old_notes();
        if applied || used == Some(true) {
            return self.close_and_lose(&accepted) || self.should_close(window, cx);
        }
        // Stay at the result of a write that failed.
        match used {
            Some(_) => self.app.page = Page::Sessions,
            None => self.app.open_campaign(CampaignTab::Packages),
        }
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
        self.window = Some(WindowPlace {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            state,
        });
    }

    /// Save what this computer remembers, when it changed and no drag still changes it.
    fn remember(&mut self, cx: &App) {
        const RETRY: Duration = Duration::from_secs(5);
        if cx.has_active_drag() {
            return;
        }
        if let Some(at) = self.state_retry
            && let Some(left) = RETRY.checked_sub(at.elapsed())
        {
            self.ctx.request_repaint_after(left);
            return;
        }
        let widths = kit::edge::column_widths(cx);
        let last = self.places.last.clone();
        let now = self.app.ui_state_now(widths, self.window, last);
        if self.app.ui_store.save(&now) {
            self.state_retry = None;
        } else {
            self.state_retry = Some(Instant::now());
            self.ctx.request_repaint_after(RETRY);
        }
    }

    fn notes_beside(&self) -> bool {
        self.app.sessions.notes_open && self.app.page != Page::Sessions && !self.lookup_beside()
    }

    fn shows_session_results(&self) -> bool {
        self.app.page == Page::Sessions || self.notes_beside()
    }

    fn lookup_beside(&self) -> bool {
        self.app.lookup.place() == Place::Panel
    }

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
            .or_else(|| pages::sessions::lookup_width(self, room))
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
            (beside && pages::sessions::beside_draft(&app.sessions) != canvas).then_some(
                (theme::PANEL_DRAG_MAX_WIDTH + theme::READER_MEASURE + M + theme::L) * 2.,
            )
        });
        limit.map_or(room, |limit| room.min(limit))
    }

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

    pub fn page_width(&self, window: &Window, cx: &App) -> Pixels {
        self.work_width(window, cx) - self.side_width(window, cx).unwrap_or_default() - M * 2.0
    }

    /// Ctrl+K goes to Lookup's search from every place, in the tile on the grid or in the side
    /// panel. It never closes Lookup, so the next words are always a search.
    pub(crate) fn lookup_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        // Going into an open panel is a deliberate move, just like F6.
        if self.lookup_beside() {
            kit::pane_step::walks(window, cx);
        }
        kit::pane_step::returns_here(window, cx);
        if !pages::screen::lookup_take_keyboard(self, window, cx) {
            self.place_lookup();
            self.app.search_lookup();
        }
        cx.notify();
    }

    /// Goes to Lookup's search with the words that the DM selected. With none it is Ctrl+K.
    fn look_up(&mut self, selected: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        self.lookup_key(window, cx);
        if let Some(words) = crate::lookup::search_words(selected) {
            self.app.lookup.search_for(words);
        }
    }

    fn place_lookup(&mut self) {
        let host = pages::screen::lookup_host(self);
        self.app.lookup.host = host;
        // A link can open Lookup directly. Its tile leaves room for the Notes panel.
        self.app
            .cover_notes(crate::NotesCover::Lookup, self.lookup_beside());
    }

    fn notes_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        if self.app.campaigns.active_id().is_none() && self.app.page == Page::Sessions {
            // The page itself asks for a campaign.
            if self.app.campaigns.all().is_empty() {
                self.app.campaigns.focus_add();
                cx.notify();
            } else {
                kit::menu::open_popup("active-campaign", window, cx);
            }
            return;
        }
        let on_screen = self.app.page == Page::Screen;
        let was = self.app.sessions.notes_open;
        if on_screen
            && !(was || self.app.notes_waiting())
            && pages::screen::notes_key(self, window, cx)
        {
            cx.notify();
            return;
        }
        self.app.toggle_notes();
        if on_screen && was && !self.app.sessions.notes_open {
            pages::screen::end_refusal(self);
        }
        cx.notify();
    }

    /// Ctrl+W, from any place. The words in the panel stay as its close button keeps them.
    fn close_panel_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        // The same order as `side_column`: close the panel that shows.
        if self.lookup_beside() {
            self.app.lookup.close();
        } else if self.notes_beside() {
            self.app.sessions.notes_open = false;
            pages::screen::end_refusal(self);
        } else {
            return cx.propagate();
        }
        cx.notify();
    }

    fn trackers_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modal_open(window, cx) {
            self.place_lookup();
            pages::trackers::toggle(self);
            cx.notify();
        }
    }

    fn session_key(&mut self, list: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.page != Page::Sessions || self.modal_open(window, cx) {
            return;
        }
        pages::sessions::pane_key(self, list, window);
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
            && !pages::world::reader::save_key(self, window, cx)
            && !pages::world::reader::lookup_save_key(self, window)
            && self.pages.save.on_page()
        {
            pages::save_key(self, cx);
        }
        cx.notify();
    }

    /// A raised layer first, then the active edit (which the focused view's own listener ends,
    /// so this returns false), then the side panel.
    fn take_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if kit::field::keeps_escape(window) {
            return false;
        }
        if kit::menu::close_open_popup(window, cx) || kit::dialog::escape_open_dialog(window, cx) {
            cx.notify();
            return true;
        }
        if self.app.window_dialog_open() {
            return true;
        }
        let stack = window.context_stack();
        let note = stack.iter().find(|ctx| ctx.contains("NoteEditor"));
        let left = note.map(|ctx| ctx.contains("NoteEscaped"));
        if left == Some(false) {
            return false;
        }
        if let Some(took) = pages::world::reader::escape_key(self, window, cx) {
            cx.notify();
            return took;
        }
        if kit::field::has_own_escape(window) || pages::canvas::takes_escape(self, window, cx) {
            return false;
        }
        // A search in the Lookup tile is also a field on the page beside Notes.
        let in_lookup = pages::lookup::has_keyboard(self, window, cx);
        if in_lookup && self.escape_in_lookup(true, window, cx) {
            cx.notify();
            return true;
        }
        if left.is_none() && self.page_field_beside_panel(window, cx) {
            return false;
        }
        if pages::party::escape_spell(self, window, cx) {
            cx.notify();
            return true;
        }
        let run = self
            .app
            .encounters
            .run()
            .filter(|_| self.app.page == Page::Run);
        let close_notes =
            self.notes_beside() && !run.is_some_and(|run| run.closing() || run.ending());
        if !in_lookup && !close_notes && self.escape_in_lookup(false, window, cx) {
            cx.notify();
            return true;
        }
        let app = &mut self.app;
        let edits = !app.lookup.on_trackers() && app.lookup.reader.takes_escape();
        if close_notes {
            app.sessions.notes_open = false;
            pages::screen::end_refusal(self);
        } else if app.lookup.place() == Place::Panel
            && !edits
            && (in_lookup
                || app.page != Page::Library
                || app.library.form == crate::library::Form::Closed)
        {
            app.lookup.close();
        } else {
            if app.page == Page::Encounters
                && !edits
                && !kit::field::typing(window)
                && app.encounters.editor_open()
                && app.encounters.open.expanded.is_none()
                && app.encounters.creature_form().is_none()
            {
                app.encounters.back();
                cx.notify();
                return true;
            }
            return match app.page {
                Page::Party => !edits && pages::party::escape(self, window, cx),
                Page::Sessions => pages::sessions::escape(self, cx),
                _ => false,
            };
        }
        cx.notify();
        true
    }

    fn escape_in_lookup(
        &mut self,
        in_lookup: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let app = &mut self.app;
        let here = crate::trackers::view::AskedIn::Trackers;
        let trackers = app.lookup.on_trackers();
        if trackers && app.trackers.asking(&here).is_some() {
            app.trackers.end_asking(&here, false);
        } else if !trackers && app.lookup.drawn() && !app.lookup.reader.link_choices().is_empty() {
            app.lookup.reader.many = None;
        } else if app.lookup.place() == Place::Tile && app.lookup.cancel_accept() {
        } else if in_lookup && !trackers && app.lookup.showing() == Showing::Generated {
            app.lookup.hide_generated();
        } else if in_lookup
            && !app.lookup.reader.takes_escape()
            && !kit::field::typing(window)
            && app.lookup.reading_tracker_history()
        {
            pages::lookup::press_step(self, crate::history::Step::Back, window, cx);
        } else if in_lookup
            && !trackers
            && app.lookup.place() == Place::Tile
            && !app.lookup.reader.takes_escape()
        {
            return pages::screen::leave_lookup(self, window, cx);
        } else {
            return false;
        }
        true
    }

    fn page_field_beside_panel(&self, window: &Window, cx: &App) -> bool {
        (self.focus.contains_focused(window, cx)
            || pages::run::beside_has_keyboard(self, window, cx))
            && kit::field::typing(window)
            && (self.notes_beside() || self.lookup_beside())
    }

    /// The one focusable wrapper around the page shown. The page's keys hang on it.
    fn page_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (content, keyed) = self.page(window, cx);
        let mut area = div()
            .id("page-area")
            .track_focus(&self.focus)
            // GPUI gives a click on empty space to its nearest focusable parent.
            // The fight's command area and the Notes input accept that press.
            .on_any_mouse_down(cx.listener(|root, _, window, cx| {
                if window.default_prevented() {
                    return;
                }
                if !kit::markdown::select::pressed_words(window, cx)
                    && pages::sessions::note::press_page(root, window, cx)
                {
                    if root.app.page == Page::Run {
                        root.pages.run.pressed_page();
                    }
                    window.focus(&root.focus, cx);
                    cx.notify();
                }
                window.prevent_default();
            }))
            .relative()
            .child(kit::find::page_region())
            .flex_1()
            .min_w_0()
            .h_full()
            .px(M)
            .py(S);
        if keyed {
            area = pages::keys(self, area, window, cx);
        }
        // Beside the Notes panel, composed text goes to the note, as typed words do.
        let text = pages::sessions::note::page_text(self, window).map(|text| {
            let (focus, root) = (self.focus.clone(), cx.entity().downgrade());
            let input = move |_, _, window: &mut Window, cx: &mut App| {
                pages::sessions::note::text_input(&root, text, &focus, window, cx);
            };
            gpui::canvas(|_, _, _| {}, input).absolute().size_0()
        });
        area.children(text).child(content).into_any_element()
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, bool) {
        #[cfg(test)]
        if self.gallery.is_some() {
            return (gallery::render(self, window, cx).into_any_element(), false);
        }
        #[cfg(test)]
        if let Some(preview) = pages::reader::render_preview(self, window, cx) {
            return (preview, false);
        }
        // Only the empty page area can take text for Notes. A control that
        // disappears beside Notes still needs its normal return.
        let writing = pages::sessions::note::page_text(self, window).is_some();
        if self.app.page != Page::Run && !writing {
            kit::pane_step::settle(&self.focus, window, cx);
        }
        match self.app.content_page() {
            None => (self.no_campaign(window, cx), false),
            Some(Page::Settings) => (self.settings_page(window, cx), true),
            Some(Page::Campaign) => (self.campaign_page(window, cx), true),
            Some(_) => (pages::render_page(self, window, cx), true),
        }
    }

    fn add_campaign_in_settings(&mut self, cx: &mut Context<Self>) {
        self.app.campaigns.focus_add();
        self.app.open_tab(PageTab::Settings(SettingsTab::Account));
        cx.notify();
    }

    /// The way on from a place that needs a campaign: the menu of campaigns, or the start page,
    /// which has the form for the first one.
    fn campaign_first(&self, id: &'static str, cx: &Context<Self>) -> kit::Button {
        let add = self.app.campaigns.all().is_empty();
        let label = match add {
            true => "Create campaign",
            false => self.app.campaigns.switcher_label(),
        };
        let go = cx.listener(move |root, _, window, cx| {
            if !add {
                return kit::menu::open_popup("active-campaign", window, cx);
            }
            root.app.close_panels();
            root.app.campaigns.focus_add();
            if root.app.content_page().is_some() {
                root.show_page(Page::Encounters, cx);
            }
            cx.notify();
        });
        let button = kit::Button::secondary(id, label.to_owned()).on_click(go);
        if add { button.opens_form() } else { button }
    }

    /// The page before the first campaign, or while none is open.
    fn no_campaign(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = self.app.page;
        let first = self.app.campaigns.all().is_empty();
        let words = if first {
            "Look at the Library first"
        } else {
            "Open the Library"
        };
        let library = kit::Button::quiet("no-campaign-library", words)
            .icon(icons::LIBRARY)
            .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Library, cx)));
        let (title, then, action) = if first {
            let folder = kit::Button::quiet("no-campaign-folder", "Open an existing folder")
                .icon(icons::phosphor::FOLDER)
                .opens_form()
                .blocked(pages::settings::campaign_list::list_lock(self))
                .on_click(kit::clicked(
                    cx,
                    pages::settings::campaign_list::open_folder,
                ));
            let alone = self.app.settings.account() == crate::settings::Account::NotConnected;
            let connect = alone.then(|| {
                kit::Button::quiet("no-campaign-connect", "Connect to D&D Beyond")
                    .icon(icons::LINK)
                    .opens_form()
                    .on_click(kit::clicked(cx, |root| root.app.open_sign_in()))
            });
            let ways = [folder, library].into_iter().chain(connect);
            let ways = ways.map(|way| kit::button::flush_line([way]));
            let form = v_flex()
                .w_full()
                .gap(theme::L)
                .child(pages::settings::render_add_campaign_form(self, cx))
                .child(v_flex().items_start().gap(theme::XS).children(ways));
            (
                "Welcome to Splat",
                "Prepare sessions, run fights and keep your world in one place.",
                form,
            )
        } else {
            (
                "No campaign open",
                "Choose one of your campaigns. The Library also works without one.",
                pages::settings::campaign_list::choices(self, cx)
                    .child(kit::button::flush_line([library])),
            )
        };
        // Before the first campaign each page is the same start page.
        let purpose = (!first).then(|| kit::body_text(page.says(None)));
        let body = v_flex().gap(theme::L).children(purpose).child(action);
        let empty = kit::empty_state(icons::CAMPAIGN, title, then, Some(body));
        let header = (!first)
            .then(|| kit::Header::new(page.name()).draw(self.page_width(window, cx), window, cx));
        v_flex()
            .size_full()
            .children(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(kit::scroll_column("no-campaign", empty)),
            )
            .into_any_element()
    }

    fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.app.settings_tab;
        let mut header = kit::Header::new("Settings");
        let body = match tab {
            SettingsTab::Recording => pages::settings::render_recording(self, window, cx),
            SettingsTab::Earlier => pages::settings::earlier::render(self, window, cx),
            SettingsTab::Account => {
                if let Some(add) = pages::settings::campaign_list::add_campaign(self, cx) {
                    header = header.main(add);
                }
                let held = self.app.campaigns.held_form().map(|name| {
                    let show = kit::clicked(cx, |root| root.app.campaigns.focus_add());
                    kit::pane_step::held_form("campaign-held", "campaign", name, show)
                });
                header = header
                    .held(held)
                    .held(pages::settings::campaign_list::held_import(self, cx));
                pages::settings::render_account(self, window, cx)
            }
        };
        let tabs = SettingsTab::ALL.map(PageTab::Settings);
        self.tabbed(header, tabs, PageTab::Settings(tab), body, window, cx)
    }

    /// The window tells its observers of the new sizes, so it changes after this frame.
    fn show_text_size(&mut self, window: &Window, cx: &mut App) {
        let size = self.app.text_size;
        if self.text_size.replace(size) != Some(size) {
            let least = gpui::size(px(WINDOW_MIN_SIZE.0), px(WINDOW_MIN_SIZE.1));
            window.defer(cx, move |window, cx| {
                window.set_content_zoom(size.factor(), least, cx);
            });
        }
    }

    fn text_size_control(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        use crate::text_size::TextSize;
        let name = "Text size";
        let size = Some(self.app.text_size);
        let choice = kit::Dropdown::keyed("text-size", name, TextSize::ALL, size)
            .width(theme::CONTROL_HEIGHT * 4.0)
            .on_select(kit::on_edit(cx, |root, size: &TextSize| {
                root.app.text_size = *size;
            }));
        let help = "Applies at once on this computer. Ctrl+= and Ctrl+− resize text. Ctrl+0 restores 100%. On a canvas, all three keys zoom the board. In a note, Ctrl+0 makes the line plain text.";
        let limited = window.content_zoom() + 0.005 < self.app.text_size.factor();
        let limited = limited.then(|| {
            let percent = (window.content_zoom() * 100.0).floor();
            kit::help(format!(
                "This window has room for {percent}%. Make it larger to see the size that you chose."
            ))
        });
        v_flex()
            .child(kit::field(name, Some(help.into()), None, choice))
            .children(limited)
            .max_w(theme::READER_MEASURE)
            .into_any_element()
    }

    fn touchpad_control(&self, cx: &Context<Self>) -> AnyElement {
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
        let sample = div().h(theme::CONTROL_HEIGHT * 3.0).child(sample);
        let help = "For a touchpad. It applies at once: try it in the list below. A mouse wheel keeps its speed.";
        v_flex()
            .child(kit::field(name, Some(help.into()), None, choice))
            .child(kit::rule())
            .child(kit::target(sample, "Touchpad sample"))
            .max_w(theme::READER_MEASURE)
            .into_any_element()
    }

    fn motion_control(&self, cx: &Context<Self>) -> AnyElement {
        let less = self.app.less_motion;
        kit::Switch::new("less-motion", "Less motion", less)
            .hint("Each change shows at once. A computer that asks for less motion gets this too.")
            .on_click(cx.listener(move |root, _, _, cx| {
                root.app.less_motion = !less;
                kit::motion::less(!less, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn campaign_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = kit::Button::quiet("campaign-entries", "Open campaign entries")
            .icon(icons::DOCUMENT)
            .blocked(self.app.library.page_locked())
            .hint("This campaign’s own entries, in the Library")
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.library.show_campaign_entries();
                root.show_page(Page::Library, cx);
            }));
        let mut header = kit::Header::new("Campaign").quiet(entries);
        let tab = self.app.campaign_tab();
        let body = match tab {
            CampaignTab::Packages => {
                let page = pages::campaigns::render_packages(self, window, cx);
                header = header.main(pages::campaigns::add_package(self, cx));
                page
            }
            CampaignTab::RunSettings => pages::campaigns::render_run_settings(self, window, cx),
            CampaignTab::Link => pages::campaigns::render_link(self, window, cx),
        };
        let tabs = CampaignTab::ALL.map(PageTab::Campaign);
        self.tabbed(header, tabs, PageTab::Campaign(tab), body, window, cx)
    }

    fn tabbed<const N: usize>(
        &self,
        header: kit::Header,
        tabs: [PageTab; N],
        shown: PageTab,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match shown {
            PageTab::Campaign(_) => "campaign-tabs",
            PageTab::Settings(_) => "settings-tabs",
        };
        let at = tabs.iter().position(|tab| *tab == shown).unwrap_or(0);
        let row = kit::Segmented::new(id, tabs.map(PageTab::label), at).on_select(kit::on_edit(
            cx,
            move |root: &mut SplatRoot, at: &usize| {
                root.app.open_tab(tabs[*at]);
            },
        ));
        let header = header.tabs(row);
        kit::tabs::scope(v_flex(), id)
            .size_full()
            .child(header.draw(self.page_width(window, cx), window, cx))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (side, text) = if self.lookup_beside() {
            (Some(pages::lookup::render_panel(self, window, cx)), None)
        } else if self.notes_beside() {
            let (panel, text) = pages::sessions::panel::render(self, window, cx);
            (Some(panel), text)
        } else {
            (None, None)
        };
        pages::sessions::note::set_page_text(self, text);
        side
    }

    fn poll_spelling(&self, window: &Window, cx: &mut App) {
        let party = &self.app.party;
        let (linked, _, hand) = party.glance_revisions();
        let sheets = party.reader.members.iter().map(|m| m.name.as_str());
        let by_hand = party
            .by_hand
            .members()
            .iter()
            .map(|m| m.facts.name.as_str());
        kit::spelling::poll(
            &self.ctx,
            self.app.campaigns.active_campaign().as_ref(),
            (linked, hand),
            sheets.chain(by_hand),
            self.app.lookup.index().as_deref(),
            window,
            cx,
        );
    }

    fn dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let dialogs = [
            self.delete_dialog(window, cx),
            pages::trackers::form::dialog(self, window, cx),
            pages::trackers::history::dialog(self, window, cx),
            pages::screen::placement::dialog(self, window, cx),
            pages::encounters::add_to::dialog(self, window, cx),
            pages::sessions::fight::dialog(self, window, cx),
            pages::sessions::recording_preview(self, window, cx),
            self.review_dialog(window, cx),
            pages::library::copy_dialog(self, window, cx),
            match self.app.close_state {
                CloseState::AfterApply(_) => Some(close::waiting_for_files(self, window, cx)),
                CloseState::AfterKeys(_) => Some(close::waiting_for_keys(window, cx)),
                CloseState::Prompt(_) => Some(close::prompt(self, window, cx)),
                CloseState::Open => None,
            },
        ];
        dialogs.into_iter().flatten().collect()
    }
}

fn begin_kit_frame(window: &mut Window, cx: &mut App) {
    kit::layer::begin_frame(window, cx);
    kit::pane_step::begin_frame(window, cx);
    kit::markdown::select::begin_frame(window, cx);
    kit::tabs::begin_frame(window, cx);
    kit::menu::begin_frame(window, cx);
    kit::link_card::begin_frame(window, cx);
}

fn window_surface() -> gpui::Div {
    div()
        // GPUI calls the first listener even if an interceptor already took the press.
        .capture_key_down(kit::field::stop_composing_escape)
        .capture_key_down(kit::key_table::capture)
        .capture_key_up(kit::key_table::release)
        .capture_any_mouse_down(kit::pane_step::before_press)
        .capture_any_mouse_up(kit::pane_step::before_release)
        .child(kit::pane_step::end_frame())
        .child(kit::tooltip::forget_on_move())
        .relative()
        .size_full()
        .bg(colors().page)
        .text_color(colors().text)
        .font(theme::Type::Body.font())
        .text_size(theme::Type::Body.size_px())
}

impl Render for SplatRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        kit::probe::clear(self.probe_window);
        begin_kit_frame(window, cx);
        kit::results::begin(window, cx);
        let previous = self.app.shown_page;
        if self.places.arrive(&mut self.app) {
            self.ctx.request_repaint();
        }
        self.frame_logic(window, cx);
        self.image_warnings
            .retain(|warning| warning.shown_in == self.app.campaigns.active_id());
        for warning in &self.image_warnings {
            warning.show(cx);
        }
        self.poll_spelling(window, cx);
        if let Some(notice) = self.app.trackers.wants_notice.take() {
            pages::trackers::show(self, Some(notice));
        }
        self.place_lookup();
        places::keyboard(self, window, cx);
        kit::focus::note_focus(window, cx);
        #[cfg(test)]
        harness::drew_frame();
        self.app.begin_draw();
        pages::party::begin_draw(self);
        kit::find::begin_frame(window, cx);
        pages::screen::begin_results(self);
        let c = colors();
        let inert = self.app.window_dialog_open();
        let strip = pages::run::strip_height(self);
        let strip = strip.map(|height| pages::run::render_strip(self, height, window, cx));
        let party_bar = pages::party::render_bar(self, window, cx);
        let room = self.work_width(window, cx);
        let column = self.side_column(window, room);
        if previous != self.app.page {
            kit::pane_step::forget(window, cx);
        }
        if previous != self.app.page || !self.focus.is_focused(window) {
            pages::sessions::note::leave_page_text(self);
        }
        let side = self.side_panel(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        self.pages.save = pages::save::Focus::read(self, window, cx);
        let page = self.page_area(window, cx);
        // The page has its new width in the first frame, so its lines break again once, not at
        // each frame. The panel's edge stands too. Only what is in it comes from the right.
        // A panel that was open when the DM left the page is at rest when the DM comes back.
        let on = self.app.page;
        let which = (on, column.as_ref().map(kit::EdgeColumn::key));
        let away = kit::motion::follow(
            "side-panel-motion",
            &which,
            0.0,
            kit::motion::Length::Panel,
            |(page, was), _| f32::from(u8::from(*page == on && was.is_none())),
            window,
            cx,
        );
        let side = side.zip(column).map(|(side, column)| {
            let head = pages::run::beside(self, column.width(room, cx), window, cx);
            let inside = v_flex()
                .relative()
                .size_full()
                .children(head)
                .child(div().flex_1().min_h_0().child(side))
                .when(away > 0.0, |inside| {
                    let inside = inside.left((theme::L + theme::XS) * away);
                    inside.opacity(1.0 - 0.75 * away)
                });
            let side = div()
                .size_full()
                .when(away > 0.0, |side| side.overflow_hidden())
                .border_l(theme::HAIRLINE_WIDTH)
                .border_color(c.hairline)
                .child(inside);
            column.render(room, side, window, cx)
        });
        pages::run::end_draw(self);
        self.settle_refusal(cx);
        // Session and the Notes panel already show the reason beside the action.
        if let Some(why) = self.app.sessions.identity_refusal.take()
            && !self.shows_session_results()
        {
            self.undo.notice = Some(why);
        }
        self.report_redo_copies(cx);
        let results = kit::results::Overlay {
            width: self.page_width(window, cx),
            page: self.app.page as usize,
            notice: self.undo.notice.clone(),
        };
        let row = flex_row().relative().flex_1().min_h_0().max_w(room);
        let main = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(c.page)
            .children(strip)
            .child(row.child(page).children(side).child(results))
            .children(party_bar)
            .children(pages::screen::pin_footer(self, cx))
            .children(self.file_notice(cx))
            .children(pages::sessions::render_banner(self, window, cx));
        places::observe(self, window, cx);
        let rail = rail::render(self, window, cx);
        let rail = rail.when(inert, |rail| rail.opacity(0.6));
        let rail = rail::column(window).render(window.viewport_size().width, rail, window, cx);
        links::saved_name(self, window, cx);
        let dialogs = self.dialogs(window, cx);
        pages::world::reader::end_draw(self, window);
        self.listeners(window_surface().id("splat-root"), window, cx)
            .flex()
            .flex_row()
            // First, so a touchpad's scroll has its speed before anything sees it.
            .child(touchpad::listener(self.app.touchpad_speed))
            .child(on_press(self.ctx.clone(), cx))
            .child(rail)
            .child(main)
            .children(keys::layer(self, window, cx))
            .children(live_rolls::layer(self, window, cx))
            .children(dialogs)
            .child(kit::markdown::select::end_frame(self.focus.clone()))
    }
}

type Surface = gpui::Stateful<gpui::Div>;

impl SplatRoot {
    fn listeners(&self, surface: Surface, window: &Window, cx: &mut Context<Self>) -> Surface {
        let (ctx, on_release) = (self.ctx.clone(), self.ctx.clone());
        let alt = window.modifiers().alt;
        let surface = surface
            .key_context("SplatRoot")
            .capture_any_mouse_down(cx.listener(|root, _, window, cx| {
                pages::run::note_keyboard(root, window, cx);
            }))
            .capture_any_mouse_up(cx.listener(|root, _, window, cx| {
                pages::run::note_keyboard(root, window, cx);
            }))
            .capture_any_mouse_down(move |event, window, cx| {
                kit::roll_link::dismiss(&ctx, window);
                kit::roll_link::leave_place(&ctx, window, cx);
                kit::link_card::pressed(window, cx);
                if kit::menu::press_outside(event.position, event.button, window, cx) {
                    cx.stop_propagation();
                }
            })
            .capture_key_down(cx.listener(|root, event, window, cx| {
                if root.app.page == Page::Sessions {
                    pages::sessions::navigate(root, event, window, cx);
                }
            }))
            .capture_key_up(
                cx.listener(move |root, event: &gpui::KeyUpEvent, window, _| {
                    if event.keystroke.key == "z" {
                        root.undo_key_up();
                    }
                    on_release.tick_clock();
                    if matches!(&*event.keystroke.key, "space" | "enter")
                        && !kit::field::typing(window)
                    {
                        on_release.set(recovery::SUBMITTED, ());
                    }
                }),
            )
            .on_action(cx.listener(|root, file: &kit::OpenFile, _, cx| root.open_file(file, cx)))
            .on_action(cx.listener(|root, _: &ToggleLookup, window, cx| {
                root.lookup_key(window, cx);
            }))
            .on_action(cx.listener(|root, words: &LookUp, window, cx| {
                root.look_up(&words.0, window, cx);
            }))
            .on_action(cx.listener(|root, _: &LookUpSelection, window, cx| {
                let words = kit::markdown::select::words(window, cx).unwrap_or_default();
                root.look_up(&words, window, cx);
            }))
            .on_action(cx.listener(|root, pane: &ToggleSessionPane, window, cx| {
                root.session_key(pane.list, window, cx);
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
            .on_action(cx.listener(|root, _: &pages::lookup::Back, window, cx| {
                pages::lookup::press_step(root, crate::history::Step::Back, window, cx);
            }))
            .on_action(cx.listener(|root, _: &pages::lookup::Forward, window, cx| {
                pages::lookup::press_step(root, crate::history::Step::Forward, window, cx);
            }));
        places::listeners(keys::listeners(surface, cx), cx)
            .on_key_down(cx.listener(pages::canvas::zoom_key))
            .on_modifiers_changed(cx.listener(pages::canvas::drag_modifiers))
            .on_key_down(cx.listener(pages::screen::key_down))
            .on_key_down(cx.listener(pages::rename_key))
            .when(self.app.page == Page::Screen, |root| {
                root.on_modifiers_changed(move |event, window, _| {
                    if event.modifiers.alt != alt {
                        window.refresh();
                    }
                })
            })
            // An Escape that nothing took goes to the list of the page. On a page without a list,
            // a field beside a panel gives the keyboard to the page, so that the next Escape can
            // close the panel.
            .on_key_down(cx.listener(|root, event, window, cx| {
                if !keys::is(keys::AppKey::Escape, event, cx)
                    || root.modal_open(window, cx)
                    || kit::field::in_context("NoteEditor", window)
                {
                    return;
                }
                let field = root.page_field_beside_panel(window, cx);
                if !kit::pane_step::to_list(&root.focus, window, cx) {
                    if !field {
                        return;
                    }
                    window.focus(&root.focus, cx);
                }
                cx.stop_propagation();
            }))
            .on_key_down(pages::run::key_listener(cx, pages::run::KeySource::Beside))
            .on_key_down(cx.listener(Self::undo_key))
            .capture_action(
                cx.listener(|root, _: &gpui_component::input::Undo, window, cx| {
                    root.undo_in_field(false, window, cx);
                }),
            )
            .capture_action(
                cx.listener(|root, _: &gpui_component::input::Redo, window, cx| {
                    root.undo_in_field(true, window, cx);
                }),
            )
    }
}

/// A mouse button is down. What a press can move waits until it is up.
pub(crate) const PRESSED: crate::state_context::Slot<()> =
    crate::state_context::Slot::new("pointer-pressed");

/// Each press and scroll in the window, also on a raised element (a canvas card, a menu), where a listener
/// of the surface gets none. A press can come long after the last frame. The frame clock moves to
/// it, so a timed result that the press starts is not born old.
fn on_press(ctx: StateContext, cx: &Context<SplatRoot>) -> impl IntoElement {
    let pressed = cx.listener(|root, event: &gpui::MouseDownEvent, window, cx| {
        kit::results::input(kit::results::Input::Press(event.position), window, cx);
        root.places.pressed(false);
        pages::sessions::note::leave_page_text(root);
        root.cancel_undo(true, cx);
        if pages::canvas::note_input(root, Some(event)) {
            cx.stop_propagation();
        }
    });
    // A file from another program: the DM pressed the pointer in that window.
    let dropped = cx.listener(|root, _: &gpui::MouseUpEvent, _, cx| root.cancel_undo(true, cx));
    let released = cx.listener(|root, _: &gpui::MouseUpEvent, _, _| pages::trackers::release(root));
    let scrolled = cx.listener(|root, _: &gpui::ScrollEvent, window, cx| {
        kit::results::input(kit::results::Input::Wheel, window, cx);
        root.cancel_undo(false, cx);
    });
    let listen = move |_, _, window: &mut Window, _: &mut App| {
        let down = ctx.clone();
        window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                down.tick_clock();
                down.set(PRESSED, ());
                pressed(event, window, cx);
            }
        });
        window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                scrolled(event, window, cx);
            }
        });
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                ctx.tick_clock();
                ctx.set(recovery::SUBMITTED, ());
                if ctx.take(PRESSED).is_some() {
                    released(event, window, cx);
                    window.refresh();
                } else {
                    dropped(event, window, cx);
                }
            }
        });
    };
    gpui::canvas(|_, _, _| {}, listen).absolute().size_0()
}
