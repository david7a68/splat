//! The GPUI app: the window, the root view (`SplatRoot`) and the shell around the pages (the rail,
//! the page switch, the run strip, the side panels, the close prompt, the global keys and the
//! background poll). `docs/development.md` (How the app runs) and `docs/design-system.md` (Kit)
//! describe it.
//!
//! The root owns the app's state (`crate::Splat`), its state context
//! (`crate::state_context::StateContext`) and the GPUI state of each page (`pages::States`).
//! Pages read the state and call its methods from event handlers (`cx.listener`); the logic stays
//! in the state types.
//!
//! Each frame (`SplatRoot::render`) first runs the frame logic that draws nothing: background
//! polls, the pages' `poll` hooks, cross-page requests (`Splat::route`), the party sync, the run's
//! place in the Timeline, the page change. Between frames one timer task reads the context's
//! waker and runs the frame logic only when background work asked for a frame.
use crate::gui::theme::TypeFace;

mod close;
mod file;
#[cfg(test)]
mod gallery;
#[cfg(test)]
pub(crate) mod harness;
#[allow(
    dead_code,
    reason = "the foundation of the kit: parts that no page calls yet"
)]
pub mod icons;
pub(crate) mod keys;
#[allow(
    dead_code,
    unused_imports,
    reason = "the foundation of the kit: parts that no page calls yet"
)]
pub mod kit;
mod links;
pub mod pages;
mod places;
mod rail;
mod recovery;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod tests;
#[allow(
    dead_code,
    reason = "the foundation of the kit: parts that no page calls yet"
)]
pub mod theme;
mod touchpad;

use crate::gui::kit::{flex_row, v_flex, wrapping_row};
use crate::state_context::StateContext;
use crate::{CampaignTab, Page, SettingsTab, Splat};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
    actions, div, prelude::*, px, size,
};
use std::time::Duration;
use theme::{M, S, colors};

actions!(
    splat,
    [
        /// Ctrl+K: Lookup beside the page.
        ToggleLookup,
        /// Ctrl+J: this session's notes beside the page.
        ToggleNotes,
        /// Ctrl+T: Trackers, a view of Lookup.
        ToggleTrackers,
        /// Ctrl+\: the Session page's list.
        ToggleSessionList,
        ToggleSessionPanel,
        /// Ctrl+E: show or hide the Markdown source of a note.
        ToggleNoteSource,
        /// Escape: close the open layer, then the notes panel or Lookup.
        Dismiss,
        /// Ctrl+S: save the draft the DM is working on (`SplatRoot::save`).
        Save,
    ]
);

/// The window's default and smallest sizes.
pub const WINDOW_SIZE: (f32, f32) = (1200.0, 800.0);
pub const WINDOW_MIN_SIZE: (f32, f32) = (960.0, 640.0);

/// How often the background poll looks for reported work between frames.
pub(crate) const POLL_EVERY: Duration = Duration::from_millis(50);

/// Open the GPUI app's window and run until it closes.
pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        init(cx);
        let options = WindowOptions {
            window_bounds: Some(window_bounds(cx)),
            window_min_size: Some(size(px(WINDOW_MIN_SIZE.0), px(WINDOW_MIN_SIZE.1))),
            titlebar: Some(TitlebarOptions {
                title: Some("Splat".into()),
                ..Default::default()
            }),
            app_id: Some("splat".to_owned()),
            ..Default::default()
        };
        let opening = cx.open_window(options, |window, cx| {
            let root = cx.new(|cx| SplatRoot::new(Splat::default(), window, cx));
            cx.new(|cx| gpui_component::Root::new(root, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("Splat could not open its window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
    });
}

/// The main window's size and place as the DM left them, when it is still on a screen; else
/// the default size, centred.
fn window_bounds(cx: &App) -> WindowBounds {
    let kept = crate::ui_state::Store::user()
        .load()
        .windows
        .remove(crate::ui_state::MAIN_WINDOW)
        .map(|place| {
            let bounds = Bounds::new(
                gpui::point(px(place.x), px(place.y)),
                size(
                    px(place.width.max(WINDOW_MIN_SIZE.0)),
                    px(place.height.max(WINDOW_MIN_SIZE.1)),
                ),
            );
            (bounds, place.state)
        })
        .filter(|(bounds, _)| {
            cx.displays()
                .iter()
                .any(|display| display.bounds().intersects(bounds))
        });
    use crate::ui_state::WindowState;
    match kept {
        Some((bounds, WindowState::Normal)) => WindowBounds::Windowed(bounds),
        Some((bounds, WindowState::Maximized)) => WindowBounds::Maximized(bounds),
        Some((bounds, WindowState::FullScreen)) => WindowBounds::Fullscreen(bounds),
        None => WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)),
            cx,
        )),
    }
}

/// The window's title: the open campaign and the page, then the app (`Emberfall · Encounters
/// — Splat`); the page alone with no campaign.
pub(crate) fn window_title(campaign: Option<&str>, page: Page) -> String {
    match campaign {
        Some(name) => format!("{name} · {} — Splat", page.name()),
        None => format!("{} — Splat", page.name()),
    }
}

/// Install the GPUI-wide parts: gpui-component, Splat's theme and fonts, and the global keys.
pub fn init(cx: &mut App) {
    theme::install(cx);
    // The app's keys and the page tables GPUI binds, from their rows only (`keys`).
    keys::bind(cx);
    cx.bind_keys(kit::markdown_source::bindings());
    cx.bind_keys(kit::find::bindings(cx));
    // Every close of a window passes here, whatever closed it (the title bar, Ctrl+Q, a close
    // after an Apply): what the kit kept for it goes.
    cx.on_window_closed(|cx, window| kit::window_closed(window, cx))
        .detach();
}

/// What the rail says about the D&D Beyond account (`crate::Connection`).
fn connection(app: &Splat, session: bool) -> crate::Connection {
    if app.settings.connecting() {
        crate::Connection::Connecting
    } else if app.settings.refresh_failing() {
        crate::Connection::Failing
    } else if session {
        crate::Connection::Connected
    } else {
        crate::Connection::Offline
    }
}

/// The root view: the app's state, its state context, and every page's GPUI state.
pub struct SplatRoot {
    /// The app's state (`crate::Splat`).
    pub app: Splat,
    /// The context that the state's methods take: typed slots, the pass and the waker.
    pub ctx: StateContext,
    /// Each page's GPUI-only state (`pages::States`).
    #[allow(
        dead_code,
        reason = "each page keeps its GPUI state here; some fields wait for their page"
    )]
    pub pages: pages::States,
    /// The page area's handle (`page_area`), this window's one place for the keyboard while no
    /// control has it: the keyboard is with the page, not with a field. The shell tracks it on
    /// the one wrapper around the page shown, and no page has a focusable element of its own
    /// around its content (the design lint's `page-focus` rule), so the Notes panel's typed
    /// words and the DM screen's keys ask only this handle whether a control has the keyboard.
    pub focus: FocusHandle,
    /// This window's link card (`kit::link_card`): its state, its wait, what the last frame
    /// drew of it. It goes with the window.
    pub(crate) cards: kit::link_card::Owner,
    /// What `remember` last wrote, so an unchanged frame writes nothing.
    remembered: Option<crate::ui_state::UiState>,
    /// This window's Back and Forward (`places`), for the session of the app only.
    pub(crate) places: crate::places::Places,
    /// This window's size and place now, and the other windows' as last saved.
    windows: std::collections::BTreeMap<String, crate::ui_state::WindowPlace>,
    /// The title this window shows (`window_title`), set only when it changes.
    title: String,
    /// The `Report a problem` button this window last pressed (`keys::report_section`): its
    /// result shows beside that button until Keys opens again or the page changes.
    pub(crate) reported: Option<&'static str>,
    file_warning: Option<file::Warning>,
    #[cfg(test)]
    opened_files: Vec<String>,
    _poll: Option<Task<()>>,
    /// The keyboard comes back to the root when the focused element leaves the window
    /// (`SplatRoot::new`), and the root's Escape runs before any page's own Escape binding.
    _keys: Vec<gpui::Subscription>,
    /// Tests only: the kit gallery in place of the page.
    #[cfg(test)]
    pub(crate) gallery: Option<gallery::Gallery>,
    /// Tests only: this window's number for the harness's records (`kit::probe::window`).
    #[cfg(test)]
    pub(crate) probe_window: u64,
}

impl SplatRoot {
    /// Build the root over `app` (a fresh `Splat::default()`, or a test fixture's), restore what
    /// this computer remembers, set up each page, and start the background poll.
    pub fn new(mut app: Splat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = app.restore();
        let focus = cx.focus_handle();
        let mut root = Self {
            app,
            ctx: StateContext::new(),
            pages: pages::States::default(),
            focus,
            cards: Default::default(),
            remembered: None,
            places: Default::default(),
            windows: saved.windows.clone(),
            title: String::new(),
            reported: None,
            file_warning: None,
            #[cfg(test)]
            opened_files: Vec::new(),
            _poll: None,
            _keys: Vec::new(),
            #[cfg(test)]
            gallery: None,
            #[cfg(test)]
            probe_window: kit::probe::window(),
        };
        kit::edge::restore_column_widths(saved.column_widths, cx);
        window.focus(&root.focus, cx);
        // Before the pages' own interceptors, so the root sees a key before they act on it.
        root._keys = root.watch_keys(window, cx);
        pages::init(&mut root, window, cx);
        root.watch_close(window, cx);
        root._poll = Some(root.start_poll(window, cx));
        root
    }

    /// The window's keys reach the root wherever the keyboard was:
    /// - When the focused element leaves the window (a closed panel, a field a keyboard act
    ///   took away), GPUI sends keys to no view of Splat's. The root takes the keyboard back in
    ///   that draw, so Escape, Ctrl+K and the page's keys still work, whatever had focus.
    /// - Escape: the root's own order (an open menu, a dialog, the notes panel, Lookup) runs
    ///   before any binding of a page or a part. What the root does not take goes on to the page's
    ///   binding, then to the focused field's `on_escape`.
    fn watch_keys(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::Subscription> {
        let lost = cx.on_focus_lost(window, |root, window, cx| {
            window.focus(&root.focus, cx);
        });
        let root = cx.entity().downgrade();
        let this_window = window.window_handle();
        let clock = self.ctx.clone();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            // Interceptors run before any binding or key listener: the frame clock moves to the
            // key's time before anything the key starts reads it (a timed result's birth).
            if window.window_handle() == this_window {
                clock.tick_clock();
                if matches!(event.keystroke.key.as_str(), "enter" | "escape")
                    || event.keystroke.modifiers.control
                {
                    clock.set(recovery::SUBMITTED, ());
                }
            }
            let keystroke = &event.keystroke;
            if keystroke.key != "escape"
                || keystroke.modifiers.modified()
                || window.window_handle() != this_window
            {
                return;
            }
            // Escape's order. First: a drag in progress ends where it is, and drops nothing
            // (`kit::drag::escape`).
            if kit::drag::escape(window, cx) {
                cx.stop_propagation();
                return;
            }
            // Then a link's card the last frame drew (`kit::link_card`), over the find bar, the
            // note's `/` menu and everything after.
            if let Some(cards) = root.upgrade().map(|root| root.read(cx).cards.clone())
                && kit::link_card::escape(&cards, window, cx)
            {
                cx.stop_propagation();
                return;
            }
            // An open find bar's Escape closes it (`kit::find`); an open link picker's too
            // (`kit::NoteEditor`, which takes it itself).
            if kit::find::bar_has_keyboard(window)
                || kit::note_editor::link_picker_has_keyboard(window)
            {
                return;
            }
            // A DM screen tile that holds the keyboard takes it next (its open search closes).
            let took = root
                .update(cx, |root, cx| {
                    let took = pages::screen::take_escape(root, window, cx)
                        || root.take_escape(window, cx);
                    cx.notify();
                    took
                })
                .unwrap_or(false);
            if took {
                cx.stop_propagation();
            }
        });
        // Coming back from Obsidian or a file manager: the files are checked again, so a file
        // deleted or written there shows at once (`requests::WINDOW_ACTIVATED`).
        let activation = cx.observe_window_activation(window, |root, window, cx| {
            // A Ctrl+Z held as the window lost the keyboard ends.
            kit::undo_key::activation(window, cx);
            if !window.is_window_active() {
                kit::markdown::select::cancel(window, cx);
            }
            if window.is_window_active() {
                root.ctx
                    .set(splat_content_ui::requests::WINDOW_ACTIVATED, true);
                root.ctx.request_repaint();
                cx.notify();
            }
        });
        // An open menu's keys (`kit::menu::watch_keys`).
        let menu = kit::menu::watch_keys(cx);
        vec![lost, escape, activation, menu]
    }

    /// The timer task between frames: when background work reported a change through the
    /// context's waker, run the frame logic and ask for a frame.
    fn start_poll(&self, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        let waker = self.ctx.waker();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                if !waker.take_due() {
                    continue;
                }
                let alive = this.update_in(cx, |root, window, cx| {
                    root.frame_logic(window, cx);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
    }

    /// The window's close button: an edit in its pause is saved now; anything that would be
    /// lost opens the close prompt instead (`close::prompt`).
    fn watch_close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let root = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            root.update(cx, |root, cx| root.should_close(window, cx))
                .unwrap_or(true)
        });
    }

    /// Whether the window may close now.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // An Apply writes notes, routes and sheets on its own thread: quitting between two of
        // its writes would leave them out of step. The window closes when its result is in.
        if self.app.campaign_content.applying() {
            self.app.close_after_apply = true;
            // The frames go on while the close waits, so the Apply's end is read even if
            // nothing else asks for one.
            self.ctx.request_repaint();
            cx.notify();
            return false;
        }
        let app = &mut self.app;
        app.sessions.flush();
        app.world_page.reader.texts().save_pending();
        crate::timeline::checks::settle_length(&mut app.timeline, None);
        app.timeline.run_open = app.encounters.has_run();
        app.timeline.save();
        self.checkpoint();
        let app = &mut self.app;
        if !app.discard_on_close && !app.unsaved_items().is_empty() {
            app.confirm_close = true;
            // The prompt is the one layer: an open menu or the Keys panel (drawn above dialogs)
            // closes, so nothing covers it.
            kit::menu::close_open_popup(window, cx);
            cx.notify();
            return false;
        }
        true
    }

    /// What the window shows, for Ctrl+Z (`kit::undo_key::begin_frame`): the page, its tab and
    /// whether a modal is open. A key for another view than the one drawn presses no Undo of
    /// the drawn one (a page changed by a key, with no frame between).
    fn undo_view(&self, window: &Window, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut view = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&self.app.page).hash(&mut view);
        std::mem::discriminant(&self.app.settings_tab).hash(&mut view);
        std::mem::discriminant(&self.app.campaign_tab()).hash(&mut view);
        self.app.campaigns.active_id().hash(&mut view);
        self.modal_open(window, cx).hash(&mut view);
        view.finish()
    }

    /// Ctrl+Z that no field, page or part took (`kit::undo_key`): the newest Undo of the
    /// keyboard's scope, pressed as its button is, after this listener (the press updates the
    /// root).
    fn undo_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !keys::is(keys::AppKey::Undo, event, cx) {
            return;
        }
        let view = self.undo_view(window, cx);
        if let Some(press) = kit::undo_key::key_down(event, &self.focus, view, window, cx) {
            cx.stop_propagation();
            if let Some(press) = press {
                window.defer(cx, move |window, cx| press(window, cx));
            }
        }
    }

    /// Whether a modal is open: the close prompt or the copy dialog (`Splat::modal_open`).
    pub fn modal_open(&self, window: &Window, cx: &App) -> bool {
        self.app.copy_dialog.is_some()
            || self.app.confirm_close
            || kit::menu::any_open(window, cx)
            || kit::dialog::any_open(window, cx)
    }

    /// Go to a page (the rail, a link). The page change's follow-up runs in the next frame.
    pub fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        // Both the rail and the fight's back link return to the ledger. The same
        // guard as window Back keeps a draft that still needs the DM's attention.
        if self.app.visible_page() == Some(Page::Run)
            && page == Page::Encounters
            && let Some(active) = self.app.campaigns.active_campaign()
        {
            self.app.encounters.return_to(None, &active);
        }
        self.app.page = page;
        self.reported = None;
        cx.notify();
    }

    /// The frame logic that draws nothing. Runs at the start of every frame and from the
    /// background poll. Its two passes (`StateContext::begin_pass`) are before and after the
    /// pages' polls.
    pub fn frame_logic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        app.campaign_content.tick(ctx, &app.campaigns);
        let (epoch, session) = app.poll_background(ctx);
        let modal = app.copy_dialog.is_some() || app.confirm_close;
        app.sync_party(ctx, epoch, session.clone());
        app.sessions.on_page = app.page == Page::Sessions;
        app.sessions.modal = modal;
        // The pages' own polls (their GPUI state follows the app's).
        pages::poll(self, window, cx);
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        if app.notes_gave_way && !app.lookup.open {
            app.notes_gave_way = false;
            app.sessions.notes_come_back();
        }
        app.apply_tracker_act();
        app.add_tracker_act_to_timeline();
        // A pressed dice number: the run rolls it, or it is a preview.
        app.route_rolls(ctx);
        app.route(ctx);
        if app.follow_page_change() == Some(Page::Screen) {
            pages::screen::tiles_hidden(self, &pages::screen::Left::All);
        }
        // After the routing above, which can change what a reader shows.
        pages::end_heading_asks(self);
        let Self { app, ctx, .. } = self;
        if app.close_after_apply && app.campaign_content.applying() {
            ctx.request_repaint();
        }
        if app.close_after_apply && !app.campaign_content.applying() {
            app.close_after_apply = false;
            // The Apply's result is in: the close the DM asked for goes on, through the guard
            // (a draft still opens the prompt; after Discard and close, nothing does).
            if app.discard_on_close || self.should_close(window, cx) {
                window.remove_window();
                return;
            }
        }
        self.poll_drafts();
        self.follow_window(window);
        self.remember(cx);
    }

    /// This window's title and its size and place follow the app: each is set or kept only
    /// when it changed.
    fn follow_window(&mut self, window: &mut Window) {
        let campaigns = &self.app.campaigns;
        let active = campaigns.active_id();
        let title = window_title(
            campaigns
                .all()
                .iter()
                .find(|campaign| Some(campaign.id) == active)
                .map(|campaign| campaign.name.as_str()),
            self.app.page,
        );
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        use crate::ui_state::WindowState;
        // Each state's bounds are its size as a window, to go back to.
        let (bounds, state) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, WindowState::Normal),
            WindowBounds::Maximized(bounds) => (bounds, WindowState::Maximized),
            WindowBounds::Fullscreen(bounds) => (bounds, WindowState::FullScreen),
        };
        let place = crate::ui_state::WindowPlace {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            state,
        };
        if self.windows.get(crate::ui_state::MAIN_WINDOW) != Some(&place) {
            self.windows
                .insert(crate::ui_state::MAIN_WINDOW.to_owned(), place);
        }
    }

    /// Close the window, or, while an Apply writes, as soon as its result is in.
    pub(crate) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app.campaign_content.applying() {
            self.app.close_after_apply = true;
            // The frames go on while the close waits, so the Apply's end is read even if
            // nothing else asks for one.
            self.ctx.request_repaint();
            cx.notify();
        } else {
            window.remove_window();
        }
    }

    /// Save what this computer remembers, when it changed. A drag (a splitter's) writes the file
    /// once, when it ends, and not on each frame of it.
    fn remember(&mut self, cx: &App) {
        if cx.has_active_drag() {
            return;
        }
        let mut now = self.app.ui_state_now(kit::edge::column_widths(cx));
        now.windows = self.windows.clone();
        if self.remembered.as_ref() != Some(&now) {
            self.app.ui_store.save(&now);
            self.remembered = Some(now);
        }
    }

    /// The side panel beside the page, when one is open: Lookup, or the session's notes (not on
    /// the Session page, which has the note itself). Lookup shares space with creature search
    /// beside an encounter or group. A dragged width takes precedence over either default.
    fn side_column(&self, window: &Window, room: gpui::Pixels) -> Option<kit::EdgeColumn> {
        let (key, name) = if self.app.lookup.place() == crate::lookup::Place::Panel {
            ("lookup", "Lookup")
        } else if self.app.sessions.notes_open && self.app.page != Page::Sessions {
            ("session_notes", "session notes")
        } else {
            return None;
        };
        Some(self.panel_column(window, room, key, name))
    }

    fn panel_column(
        &self,
        window: &Window,
        room: gpui::Pixels,
        key: &'static str,
        name: &'static str,
    ) -> kit::EdgeColumn {
        let natural = pages::encounters::lookup_width(self, room).unwrap_or_else(|| {
            px(crate::design::side_panel_width(f32::from(
                window.viewport_size().width,
            )))
        });
        kit::EdgeColumn::new(
            key,
            kit::edge::Side::Right,
            natural,
            theme::PANEL_MIN_WIDTH..=theme::PANEL_DRAG_MAX_WIDTH,
        )
        .page_keeps(theme::PANEL_LEAVES_PAGE)
        .name(name)
    }

    /// Include the saved drag even while Lookup is closed.
    fn lookup_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        let room = window.viewport_size().width - self.rail_width(window, cx);
        self.panel_column(window, room, "lookup", "Lookup")
            .width(room, cx)
    }

    /// The rail's width now: worked out from the page shown and the DM's dragged widths at each
    /// call, never kept, so a draw and an event read the same width from the same state.
    pub fn rail_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        rail::width(self, window, cx)
    }

    /// The side panel's width now (its border included), or `None` with no panel open: worked
    /// out from the panels' state at each call (`side_column`), so an event after Ctrl+K opened
    /// Lookup reads the panel open, before any frame draws it.
    pub fn side_width(&self, window: &Window, cx: &App) -> Option<gpui::Pixels> {
        let room = window.viewport_size().width - self.rail_width(window, cx);
        self.side_column(window, room)
            .map(|column| column.width(room, cx))
    }

    /// The page's own width: the window less the rail, the side panel and the page's sides. One
    /// rule for every page that lays out by its width, and for every event that reads it.
    pub fn page_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        window.viewport_size().width
            - self.rail_width(window, cx)
            - self.side_width(window, cx).unwrap_or_default()
            - M * 2.0
    }

    /// The account's connection now.
    fn connection(&self) -> crate::Connection {
        let (_, session) = self.app.settings.campaign_session();
        connection(&self.app, session.is_some())
    }

    // The global keys (`update`'s shortcuts), each refused while a modal is open.

    fn toggle_lookup(&mut self, _: &ToggleLookup, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        // The open side panel takes the keyboard when the keyboard is outside it, so its own
        // keys (Alt+Left) are in reach from any page; from inside, Ctrl+K closes it.
        if self.app.lookup.open
            && self.app.lookup.place() == crate::lookup::Place::Panel
            && !pages::lookup::has_keyboard(self, window, cx)
        {
            self.app.lookup.take_keyboard();
            cx.notify();
            return;
        }
        self.lookup_key(window, cx);
    }

    /// Ctrl+K and the rail's `Lookup`: while the grid shown has the Lookup tile, the tile takes
    /// the keyboard with its search selected (in Play; in Arrange nothing happens); else the
    /// side panel opens or closes.
    pub(crate) fn lookup_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !pages::screen::lookup_take_keyboard(self, window, cx) {
            self.place_lookup(window, cx);
            self.app.toggle_lookup();
        }
        cx.notify();
    }

    /// Where Lookup is drawn now: in the Lookup tile of the grid drawn, else as the side panel
    /// while it is open. Once a frame, after the frame's logic and before the shell is measured,
    /// and again at each key that opens Lookup, so the draw and the keys read one decision
    /// (`pages::screen::lookup_host`) at the moment they act.
    fn place_lookup(&mut self, window: &Window, cx: &App) {
        let host = pages::screen::lookup_host(self, window, cx);
        self.app.lookup.set_host(host);
    }

    fn toggle_notes(&mut self, _: &ToggleNotes, window: &mut Window, cx: &mut Context<Self>) {
        self.notes_key(window, cx);
    }

    fn notes_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.modal_open(window, cx) {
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
    }

    fn return_from_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(origin) = self.pages.sessions.planner.notes_origin.take() {
            window.focus(&origin, cx);
        }
    }

    fn toggle_trackers(&mut self, _: &ToggleTrackers, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        self.place_lookup(window, cx);
        // In its tile Lookup is always shown, so the Notes panel need not give way.
        if self.app.lookup.place() == crate::lookup::Place::Closed
            || self.app.lookup.place() == crate::lookup::Place::Panel
        {
            self.app.notes_give_way();
        }
        self.app.lookup.toggle_trackers();
        cx.notify();
    }

    fn toggle_session_panel(
        &mut self,
        _: &ToggleSessionPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app.page == Page::Sessions
            && !self.modal_open(window, cx)
            && self.app.sessions.panel_available()
        {
            self.app.sessions.gv_toggle_panel();
            cx.notify();
        }
    }

    fn toggle_session_list(
        &mut self,
        _: &ToggleSessionList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open(window, cx) {
            return;
        }
        if self.app.page == Page::Sessions && self.app.sessions.list_toggle_key() {
            self.app.sessions.toggle_list();
            cx.notify();
        }
    }

    /// Outside a focused editor, Ctrl+E acts on the session note on screen.
    fn toggle_note_source(
        &mut self,
        _: &ToggleNoteSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open(window, cx) || self.app.page != Page::Sessions {
            return;
        }
        pages::sessions::toggle_note_source(self, window, cx);
        cx.notify();
    }

    /// Ctrl+S, with one owner for the whole window, side panels before the page: nothing
    /// under a modal (the close prompt, the copy dialog, a kit dialog or menu); the Notes panel's
    /// note when it had the keyboard; a DM screen tile's note when it has the keyboard
    /// (`screen::save_key`); a world entry's text when it has the keyboard
    /// (`world::reader::text_save_key`); Lookup's edit form when its fields have the keyboard
    /// (`world::reader::lookup_save_key`); else the page shown (`pages::save_key`). No page binds
    /// Ctrl+S itself, so the key saves the same thing wherever the keyboard is.
    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_open(window, cx) {
            return;
        }
        let app = &mut self.app;
        let notes_panel = app.sessions.notes_open
            && app.page != Page::Sessions
            && app.lookup.place() != crate::lookup::Place::Panel;
        if notes_panel && app.sessions.gv_note_had_focus() {
            app.sessions.gv_save_note();
        } else if !pages::screen::save_key(self, window, cx)
            && !pages::world::reader::text_save_key(self, window, cx)
            && !pages::world::reader::lookup_save_key(self, window, cx)
        {
            pages::save_key(self, cx);
        }
        cx.notify();
    }

    /// Escape as a binding (a part that dispatches `Dismiss`): the root's order
    /// (`take_escape`), else the focused view's own key listener gets it.
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if !self.take_escape(window, cx) {
            // Nothing of the root's took the Escape: the focused view's own key listener gets it
            // (a field's `on_escape`, a page's keys). Bindings run before key listeners, so
            // without this no listener under the root would ever see Escape.
            cx.propagate();
        }
    }

    /// The root's Escape, before any page's (`watch_keys`, after a link's card): an open menu;
    /// then the notes
    /// panel (not on Sessions, not over the run footer's second step); then Lookup, unless its
    /// view takes Escape itself or a Library form is open. A dialog takes Escape before all of
    /// these but the menu (`kit::Dialog`); under the close prompt or the copy dialog nothing
    /// else gets it. True when the root took it.
    fn take_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if kit::menu::escape_open_popup(window, cx) || kit::dialog::escape_open_dialog(window, cx) {
            cx.notify();
            return true;
        }
        if self.app.copy_dialog.is_some() || self.app.confirm_close {
            return true;
        }
        let app = &mut self.app;
        if app.sessions.notes_open
            && app.page != Page::Sessions
            && !(app.page == Page::Run
                && app
                    .encounters
                    .run()
                    .is_some_and(|run| run.footer_step_open()))
        {
            app.sessions.notes_open = false;
            self.return_from_notes(window, cx);
            cx.notify();
            return true;
        }
        // The focused header field cancels its own edit before Lookup closes.
        if app.page == Page::Sessions
            && app.sessions.gv_editing_details()
            && pages::sessions::editing_field(window)
        {
            return false;
        }
        let view_takes_escape = if app.lookup.on_trackers() {
            // Escape ends a typed amount, not Lookup (the field loses focus).
            if app
                .trackers
                .takes_escape(&crate::trackers::view::AskedIn::Trackers)
            {
                app.trackers
                    .end_asking(&crate::trackers::view::AskedIn::Trackers, false);
                cx.notify();
                return true;
            }
            false
        } else {
            app.lookup.reader.takes_escape()
        };
        // Lookup in its tile is not closed by Escape: a tile stays.
        if app.lookup.place() == crate::lookup::Place::Panel
            && !view_takes_escape
            && !(app.page == Page::Library && app.library.form_open())
        {
            app.lookup.close();
            cx.notify();
            return true;
        }
        false
    }

    /// The page area: the shell's one focusable wrapper around the page shown. It holds the
    /// keyboard while no control has it (`focus`: a press on blank page room, the keyboard back
    /// from a field or a closed panel), and the page's keys hang on it (`pages::keys`), so they
    /// hear a key there and from every control inside the page. The page draws only its content
    /// into it.
    fn page_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (content, keyed) = self.page(window, cx);
        let area = div()
            .id("page-area")
            .track_focus(&self.focus)
            .relative()
            .child(kit::find::page_region())
            .flex_1()
            .min_w_0()
            .h_full()
            .px(M)
            .py(S);
        let area = if keyed {
            pages::keys(self, area, cx)
        } else {
            area
        };
        // The page area's text input: beside the Notes panel, an input method's composition and
        // its commit go to the note, as typed and pasted words do (`note::NoteText`).
        let text = pages::sessions::note::page_text(self).map(|text| {
            let focus = self.focus.clone();
            let root = cx.entity().downgrade();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    pages::sessions::note::text_input(&root, text, &focus, window, cx);
                },
            )
            .absolute()
            .size_0()
        });
        area.children(text).child(content).into_any_element()
    }

    /// The page's own place: the no-campaign state where a page needs a campaign, else the page
    /// area's render hook (`pages::render_page`); with it, whether it is the page itself, whose
    /// keys the page area takes.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (AnyElement, bool) {
        #[cfg(test)]
        if self.gallery.is_some() {
            return (gallery::render(self, window, cx), false);
        }
        #[cfg(test)]
        if let Some(preview) = pages::reader::render_preview(self, window, cx) {
            return (preview, false);
        }
        if self.app.page.needs_campaign() && self.app.campaigns.active_campaign().is_none() {
            return (self.no_campaign(cx), false);
        }
        let page = match self.app.page {
            Page::Settings => self.settings_page(window, cx),
            Page::Campaign => self.campaign_page(window, cx),
            _ => pages::render_page(self, window, cx),
        };
        (page, true)
    }

    /// A page that needs a campaign, with none open: the page's purpose line, what a campaign is
    /// (no campaign yet, as at the first launch) or that none is open, and Add campaign or Choose
    /// a campaign, with the Library, which works without one, beside it.
    fn no_campaign(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.app.page;
        let no_campaigns = self.app.campaigns.all().is_empty();
        let library = kit::Button::quiet("no-campaign-library", "Open the Library")
            .icon(icons::LIBRARY)
            .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Library, cx)));
        let action = if page == Page::Campaign && no_campaigns {
            // The Campaign page's own add form is the Settings page area's part; the Library
            // starts the line below it. Not `line_start`: the line starts at the rail's edge,
            // and a hanging icon would touch it.
            v_flex()
                .items_start()
                .gap(theme::L)
                .child(pages::settings::render_add_campaign_form(self, cx))
                .child(library)
                .into_any_element()
        } else {
            let first = kit::Button::primary(
                "no-campaign-action",
                if no_campaigns {
                    "Add campaign"
                } else {
                    "Choose a campaign"
                },
            )
            .on_click(cx.listener(move |root, _, _, cx| {
                if no_campaigns {
                    root.app.campaigns.focus_add();
                }
                root.app.settings_tab = SettingsTab::Account;
                root.show_page(Page::Settings, cx);
            }));
            wrapping_row()
                .gap(theme::L)
                .child(first)
                .child(library)
                .into_any_element()
        };
        let (title, then) = if no_campaigns {
            (
                "No campaign yet",
                "Splat keeps a campaign in a folder of Markdown notes. You can edit them in any editor too, and the Library works without one.",
            )
        } else {
            (
                "No campaign open",
                "Choose one of your campaigns to work in. The Library works without one.",
            )
        };
        v_flex()
            .size_full()
            .child(kit::page_header(page.name(), None, Vec::new()))
            .child(pages::page_empty(
                page,
                icons::CAMPAIGN,
                title,
                Some(then),
                Some(action),
            ))
            .into_any_element()
    }

    /// The Settings page: its header and tabs are the shell's; Touchpad is the shell's own tab
    /// (the shell owns the touchpad speed); the other tabs are the Settings page area's.
    fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = match self.app.settings_tab {
            SettingsTab::Account => 0,
            SettingsTab::Recording => 1,
            SettingsTab::Touchpad => 2,
        };
        let tabs = kit::Segmented::new(
            "settings-tabs",
            [
                "Account and campaigns",
                "Recording and processing",
                "Touchpad",
            ],
            tab,
        )
        .on_select(crate::gui::kit::on_edit(cx, |root, index: &usize| {
            root.app.settings_tab = match index {
                0 => SettingsTab::Account,
                1 => SettingsTab::Recording,
                _ => SettingsTab::Touchpad,
            };
            root.app.processing.look_again();
        }));
        let body = match self.app.settings_tab {
            // Each tab is a pane, whose body scrolls (`kit::Pane`).
            SettingsTab::Touchpad => kit::Pane::new("settings-touchpad")
                .flush()
                .child(self.touchpad_tab(cx))
                .into_any_element(),
            SettingsTab::Recording => pages::settings::render_recording(self, window, cx),
            SettingsTab::Account => pages::settings::render_account(self, window, cx),
        };
        kit::tabs::scope(v_flex(), "settings-tabs")
            .size_full()
            .child(kit::page_header("Settings", None, Vec::new()))
            .child(tabs)
            .child(kit::rule())
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// Settings → Touchpad: the scrolling speed of this computer's touchpad.
    fn touchpad_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let speeds = crate::touchpad::TouchpadSpeed::ALL;
        let chosen = speeds
            .iter()
            .position(|(speed, _)| *speed == self.app.touchpad_speed)
            .unwrap_or(0);
        let choice = kit::Segmented::new("touchpad-speed", speeds.map(|(_, words)| words), chosen)
            .on_select(cx.listener(|root, index: &usize, _, cx| {
                if let Some((speed, _)) = crate::touchpad::TouchpadSpeed::ALL.get(*index) {
                    root.app.touchpad_speed = *speed;
                    cx.notify();
                }
            }));
        v_flex()
            .child(kit::group_heading("Touchpad", 0, false))
            .child(kit::field(
                "Scrolling speed",
                // The one setting that does not wait for a Save: the DM feels it while scrolling.
                Some(
                    format!(
                        "{} Try it as you scroll. Mouse wheels keep their speed.",
                        kit::APPLIES_AT_ONCE
                    )
                    .into(),
                ),
                None,
                choice,
            ))
            .into_any_element()
    }

    /// The Campaign page: its header (`Campaign entries` opens the Library) and tabs are the
    /// shell's; each tab's body is the Campaigns page area's.
    fn campaign_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = (self.app.campaign_tab() == CampaignTab::Packages)
            .then(|| self.app.campaign_content.context().into());
        let entries = kit::Button::quiet("campaign-entries", "Campaign entries")
            .icon(icons::DOCUMENT)
            .hint("This campaign’s own entries, in the Library")
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.library.show_campaign_entries();
                root.show_page(Page::Library, cx);
            }));
        let tab = match self.app.campaign_tab() {
            CampaignTab::Packages => 0,
            CampaignTab::RunSettings => 1,
            CampaignTab::Link => 2,
        };
        let tabs = kit::Segmented::new(
            "campaign-tabs",
            ["Packages", "Rules and runs", "Link and folder"],
            tab,
        )
        .on_select(crate::gui::kit::on_edit(cx, |root, index: &usize| {
            root.app.set_campaign_tab(match index {
                0 => CampaignTab::Packages,
                1 => CampaignTab::RunSettings,
                _ => CampaignTab::Link,
            });
        }));
        let body = match self.app.campaign_tab() {
            CampaignTab::Packages => pages::campaigns::render_packages(self, window, cx),
            CampaignTab::RunSettings => pages::campaigns::render_run_settings(self, window, cx),
            CampaignTab::Link => pages::campaigns::render_link(self, window, cx),
        };
        kit::tabs::scope(v_flex(), "campaign-tabs")
            .size_full()
            .child(kit::page_header(
                "Campaign",
                context,
                vec![entries.into_any_element()],
            ))
            .child(tabs)
            .child(kit::gap(theme::XS))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

impl Render for SplatRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        kit::probe::clear(self.probe_window);
        kit::layer::begin_frame(window, cx);
        kit::markdown::select::begin_frame(window, cx);
        kit::tabs::begin_frame(window, cx);
        kit::menu::begin_frame(window, cx);
        kit::link_card::begin_frame(&self.cards, window, cx);
        self.frame_logic(window, cx);
        kit::spelling::poll(self, window, cx);
        self.place_lookup(window, cx);
        // The one observer of the window's focus: a key that moved it brings the control with
        // the keyboard into view in this frame (`kit::focus`).
        kit::focus::note_focus(window, cx);
        // The harness counts the frames drawn with each index (`Shell::new_index_in_one_frame`).
        #[cfg(test)]
        harness::drew_frame(self.app.lookup.index().map(|index| index.generation()));
        self.app.begin_draw();
        kit::find::begin_frame(window, cx);
        kit::undo_key::begin_frame(self.undo_view(window, cx), window, cx);
        pages::screen::begin_results(self);
        let c = colors();
        let panels_inert = self.app.copy_dialog.is_some() || self.app.confirm_close;
        // Bands above the page: the run strip on any other page while a run is open; the party
        // bar on the Session page.
        let strip = (self.app.encounters.has_run() && self.app.page != Page::Run)
            .then(|| pages::run::render_strip(self, window, cx));
        let party_bar = pages::party::render_bar(self, window, cx);
        pages::sessions::prepare_banner(self);
        // One panel beside the page at a time: Lookup, or the session's notes.
        let side_room = window.viewport_size().width - self.rail_width(window, cx);
        let side_column = self.side_column(window, side_room);
        let (side, note_text) = if self.app.lookup.place() == crate::lookup::Place::Panel {
            (Some(pages::lookup::render_panel(self, window, cx)), None)
        } else if self.app.sessions.notes_open && self.app.page != Page::Sessions {
            let (panel, text) = pages::sessions::render_notes_panel(self, window, cx);
            (Some(panel), text)
        } else {
            (None, None)
        };
        // Once a frame, before the page area reads it: words typed while the keyboard is with
        // the page go to the note the Notes panel drew now, or nowhere.
        pages::sessions::note::set_page_text(self, note_text);
        // The keyboard on no element (a part that let it go): it comes back to the page area, so
        // the page's keys and the Notes panel's typed words work again.
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let page = self.page_area(window, cx);
        let main =
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(c.page)
                .children(strip)
                .children(party_bar)
                .child(flex_row().flex_1().min_h_0().child(page).children(
                    side.zip(side_column).map(|(side, column)| {
                        column.render(
                            side_room,
                            div()
                                .size_full()
                                .border_l(theme::HAIRLINE_WIDTH)
                                .border_color(c.hairline)
                                .child(side),
                            window,
                            cx,
                        )
                    }),
                ))
                // The session banner sits at the bottom, so it never moves `Next turn` under a
                // pointer parked on it (`Sessions::banner`).
                .children(pages::screen::pin_footer(self, window, cx))
                .children(self.file_notice(cx))
                .children(pages::sessions::render_banner(self, window, cx));
        // After the page drew: its list answered its search, so the place is what was shown.
        places::observe(self);
        let rail = rail::render(self, self.connection(), window, cx);
        let dialogs = [
            pages::screen::placement::dialog(self, cx),
            self.app
                .copy_dialog
                .is_some()
                .then(|| pages::library::render_copy_dialog(self, window, cx)),
            self.app
                .confirm_close
                .then(|| close::prompt(self, window, cx)),
        ];
        div()
            .id("splat-root")
            .key_context("SplatRoot")
            // A press that no control took (the rail's or a side panel's blank room) gives the
            // keyboard to the page area, as a press on the page's blank room does: the page area
            // is the one place of the keyboard with no control (`focus`).
            // A press outside an open menu closes it and goes nowhere else: here, at the root,
            // in the capture phase, before any control or splitter under it hears it.
            .capture_any_mouse_down({
                let cards = self.cards.clone();
                move |event, window, cx| {
                    // A press of any button, anywhere, ends a link's card (`kit::link_card`).
                    kit::link_card::pressed(&cards, window, cx);
                    if kit::menu::press_outside(event.position, window, cx) {
                        cx.stop_propagation();
                    }
                }
            })
            .on_any_mouse_down(cx.listener(|root, _, window, cx| {
                if !window.default_prevented() {
                    window.focus(&root.focus, cx);
                    window.prevent_default();
                }
            }))
            // The first key listener on every focus path, and an empty one: when an interceptor
            // stops a key (the root's Escape, `watch_keys`), GPUI still calls the first key
            // listener of the path once before it looks at the stop (`dispatch_key_down_up_event`).
            // Without this one, that call went to a part's own key listener: a dialog's frame
            // closed the dialog on the Escape that had closed its drop-down.
            .capture_key_down(|_, _, _| {})
            // The draft picker stays available with focus in Lookup or after
            // the current panel (and its focused control) has disappeared.
            .capture_key_down(cx.listener(|root, event, window, cx| {
                if root.app.page == Page::Sessions {
                    pages::sessions::navigate(root, event, window, cx);
                }
            }))
            // A focused button is pressed as Space or Enter comes up: the frame clock moves to
            // that time before the press's handler reads it (`watch_keys` for key downs,
            // `clock_on_press` for the pointer).
            .capture_key_up({
                let ctx = self.ctx.clone();
                move |event, window, _| {
                    ctx.tick_clock();
                    // Typing a space is ordinary input. Only a button press
                    // needs to retire a draft before the next timer tick.
                    if matches!(event.keystroke.key.as_str(), "space" | "enter")
                        && !kit::field::typing(window)
                    {
                        ctx.set(recovery::SUBMITTED, ());
                    }
                }
            })
            .on_action(
                cx.listener(|root, action: &kit::OpenFile, _, cx| root.open_file(action, cx)),
            )
            .on_action(cx.listener(Self::toggle_lookup))
            .on_action(cx.listener(Self::toggle_notes))
            .on_action(cx.listener(Self::toggle_trackers))
            .on_action(cx.listener(Self::toggle_session_list))
            .on_action(cx.listener(Self::toggle_session_panel))
            .on_action(cx.listener(Self::toggle_note_source))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(keys::toggle_keys))
            .on_action(cx.listener(keys::quit))
            .on_action(cx.listener(keys::open_settings))
            .on_action(kit::markdown::select::copy)
            .on_action(cx.listener(keys::full_screen))
            .on_action(cx.listener(keys::next_pane))
            .on_action(cx.listener(keys::previous_pane))
            .on_action(cx.listener(keys::next_tab))
            .on_action(cx.listener(keys::previous_tab))
            .on_action(cx.listener(places::back))
            .on_action(cx.listener(places::forward))
            // Ctrl+F that no note or reader on the keyboard's path took (`kit::find`).
            .on_action(cx.listener(|root, _: &kit::find::Find, window, cx| {
                let side = root.pages.lookup.panel_focus.clone();
                if !kit::find::fallback(&root.focus, side.as_ref(), window, cx) {
                    // Nothing finds here: the key goes on to the page's own key listeners.
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(pages::lookup::back))
            .on_action(cx.listener(pages::lookup::forward))
            // The mouse's side buttons step the window; over Lookup they are Lookup's.
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|root, _, window, cx| {
                    places::step(root, crate::history::Step::Back, window, cx);
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|root, _, window, cx| {
                    places::step(root, crate::history::Step::Forward, window, cx);
                }),
            )
            // The DM screen's keys, wherever the keyboard is while it is shown.
            .on_key_down(cx.listener(pages::screen::key_down))
            // The run's letters while the keyboard is beside the run page (Lookup's entry).
            .on_key_down(pages::run::key_listener(cx, pages::run::KeySource::Beside))
            // Ctrl+Z that no field, page or part took (`kit::undo_key`).
            .on_key_down(cx.listener(Self::undo_key))
            .on_key_up(|event, window, cx| kit::undo_key::key_up(event, window, cx))
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .bg(c.page)
            .text_color(c.text)
            // The fallbacks every element inherits (a field's words too); `theme::font` gives
            // measured text the same ones.
            .font(theme::font(
                theme::family::UI,
                gpui::FontWeight::NORMAL,
                gpui::FontStyle::Normal,
            ))
            .text_size(theme::Type::Body.size_px())
            // First, so a touchpad's scroll is at the chosen speed before anything sees it.
            .child(touchpad::listener(self.app.touchpad_speed))
            .child(clock_on_press(self.ctx.clone()))
            .child(rail::column(self, window).render(
                window.viewport_size().width,
                rail.when(panels_inert, |rail| rail.opacity(0.6)),
                window,
                cx,
            ))
            .child(main)
            .children(keys::layer(self, window, cx))
            .children(dialogs.into_iter().flatten())
            .child(kit::undo_key::end_frame(self.focus.clone()))
            .child(kit::markdown::select::end_frame(self.focus.clone()))
    }
}

/// The frame clock moves to the time of each press, before any handler reads it: the clock moves
/// only as a frame starts, and a press and its release can come in one frame long after the last
/// one (the pointer still on Add for half a minute), so a timed result the press starts (an Add
/// with its Undo) would be born old and end at once.
fn clock_on_press(ctx: StateContext) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let down = ctx.clone();
            window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, _| {
                if phase == gpui::DispatchPhase::Capture {
                    down.tick_clock();
                }
            });
            let up = ctx.clone();
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, _| {
                if phase == gpui::DispatchPhase::Capture {
                    up.tick_clock();
                    up.set(recovery::SUBMITTED, ());
                }
            });
        },
    )
    .absolute()
    .size_0()
}
