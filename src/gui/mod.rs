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
mod draft_links;
mod draft_review;
use draft_review::{DiscardedDraft, DraftId};
mod file;
pub(crate) mod gallery;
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
mod live_rolls;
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

use crate::gui::kit::{flex_row, v_flex};
use crate::state_context::StateContext;
use crate::{CampaignTab, CloseState, Page, SettingsTab, Splat};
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
        ToggleRolls,
        /// Ctrl+T: Trackers, a view of Lookup.
        ToggleTrackers,
        /// Ctrl+\: the Session page's list.
        ToggleSessionList,
        ToggleSessionPanel,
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
    run_window("Splat", "splat", window_bounds, |window, cx| {
        SplatRoot::new(Splat::default(), window, cx)
    });
}

/// The app and the kit gallery share a platform window, theme and key bindings.
/// Only the app restores a window or constructs a campaign and its background tasks.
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
            can_restore(
                *bounds,
                cx.displays().iter().map(|display| display.bounds()),
            )
        });
    use crate::ui_state::WindowState;
    match kept {
        Some((bounds, WindowState::Normal)) => WindowBounds::Windowed(bounds),
        Some((bounds, WindowState::Maximized)) => WindowBounds::Maximized(bounds),
        Some((bounds, WindowState::FullScreen)) => WindowBounds::Fullscreen(bounds),
        None => default_bounds(cx),
    }
}

/// The title bar and at least the minimum working area must still be reachable.
/// A window can straddle displays. Count adjacent screens together, and mirrors once.
fn can_restore(
    window: Bounds<gpui::Pixels>,
    screens: impl Iterator<Item = Bounds<gpui::Pixels>>,
) -> bool {
    let mut spans: Vec<_> = screens
        .map(|screen| window.intersect(&screen))
        .filter(|part| part.top() == window.top() && part.size.height >= px(WINDOW_MIN_SIZE.1))
        .collect();
    spans.sort_unstable_by_key(|span| span.left());
    let (mut left, mut right) = (window.left(), window.left());
    spans.iter().any(|part| {
        if part.left() > right {
            left = part.left();
        }
        right = right.max(part.right());
        right - left >= px(WINDOW_MIN_SIZE.0)
    })
}

fn default_bounds(cx: &App) -> WindowBounds {
    WindowBounds::Windowed(Bounds::centered(
        None,
        size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)),
        cx,
    ))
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

#[derive(Clone, Copy)]
enum StateRetry {
    First(std::time::Instant),
    Repeated(std::time::Instant),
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
    /// The files a partial Save and close managed to save, until the prompt ends.
    close_saved: Vec<String>,
    draft_review: draft_review::State,
    copied_draft: Option<kit::Copied<String>>,
    /// A failed window-state write waits before it retries. An idle frame does no I/O.
    state_retry: Option<StateRetry>,
    /// This window's Back and Forward (`places`), for the session of the app only.
    pub(crate) places: crate::places::Places,
    /// Per-window keyboard destinations for page changes and the Lookup panel.
    keyboard: places::Keyboard,
    /// This window's size and place now, and the other windows' as last saved.
    windows: std::collections::BTreeMap<String, crate::ui_state::WindowPlace>,
    /// The title this window shows (`window_title`), set only when it changes.
    title: String,
    /// The `Report a problem` button this window last pressed (`keys::report_section`): its
    /// result shows beside that button until Keys opens again or the page changes.
    reported: Option<&'static str>,
    copied_system: Option<kit::Copied<&'static str>>,
    /// The focused editor when the Keys panel opened, before the panel took focus.
    keys_for_note: bool,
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
            close_saved: Vec::new(),
            draft_review: Default::default(),
            copied_draft: None,
            state_retry: None,
            places: Default::default(),
            keyboard: Default::default(),
            windows: saved.windows.clone(),
            title: String::new(),
            reported: None,
            copied_system: None,
            keys_for_note: false,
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
        root.pages.settings.focus_name = root.app.campaigns.all().is_empty()
            && (root.app.page.needs_campaign() || root.app.page == Page::Settings);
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
    /// - Escape closes a raised layer first. A field on the page gets its own binding or
    ///   `on_escape` before a neighbouring panel can close.
    fn watch_keys(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::Subscription> {
        let lost = cx.on_focus_lost(window, |root, window, cx| {
            window.focus(&root.focus, cx);
        });
        let root = cx.entity().downgrade();
        let this_window = window.window_handle();
        let clock = self.ctx.clone();
        let cards = self.cards.clone();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            // Interceptors run before any binding or key listener: the frame clock moves to the
            // key's time before anything the key starts reads it (a timed result's birth).
            if window.window_handle() == this_window {
                clock.tick_clock();
                kit::roll_link::dismiss(&clock, window);
                if matches!(event.keystroke.key.as_str(), "enter" | "escape")
                    || event.keystroke.modifiers.control
                {
                    clock.set(recovery::SUBMITTED, ());
                }
            }
            let keystroke = &event.keystroke;
            if window.window_handle() == this_window
                && kit::link_card::page_key(&cards, keystroke, window)
            {
                cx.stop_propagation();
                return;
            }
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
            if kit::link_card::escape(&cards, window, cx) {
                cx.stop_propagation();
                return;
            }
            // An open find bar's Escape closes it (`kit::find`); an open link picker's too
            // (`kit::NoteEditor`, which takes it itself).
            if kit::field::clears_on_escape(window)
                || kit::find::bar_has_keyboard(window)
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
        if self.app.campaign_content.applying() {
            if !matches!(self.app.close_state, CloseState::AfterApply(_)) {
                self.app.close_state = CloseState::AfterApply(None);
            }
            kit::menu::close_open_popup(window, cx);
            // A stopped worker can drop its channel without requesting a frame.
            self.ctx.request_repaint();
            cx.notify();
            return false;
        }
        let app = &mut self.app;
        app.flush_for_close();
        self.checkpoint_for_close();
        let app = &mut self.app;
        if !app.unsaved_items().is_empty() {
            if !app.close_state.prompting() {
                self.close_saved.clear();
                app.close_state =
                    CloseState::Prompt(crate::design::memo::Revised::new(()).revision());
            }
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
        if keys::is(keys::AppKey::Undo, event, cx) {
            press_undo(event, &self.focus, self.undo_view(window, cx), window, cx);
        }
    }

    /// Whether a modal is open: the close prompt or the copy dialog (`Splat::modal_open`).
    pub fn modal_open(&self, window: &Window, cx: &App) -> bool {
        self.app.window_dialog_open()
            || kit::menu::any_open(window, cx)
            || kit::dialog::any_open(window, cx)
    }

    /// Go to a page (the rail, a link). The page change's follow-up runs in the next frame.
    pub fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        // Both the rail and the fight's back link return to the ledger. The same
        // guard as window Back keeps a draft that still needs the DM's attention.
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

    /// The frame logic that draws nothing. Runs at the start of every frame and from the
    /// background poll. Its two passes (`StateContext::begin_pass`) are before and after the
    /// pages' polls.
    pub fn frame_logic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        let applied = app.campaign_content.tick(ctx, &app.campaigns);
        // A restart can open the Library or Copy before Packages has read its local draft.
        let selection_draft = app.campaign_content.selection_draft().or_else(|| {
            app.recovery
                .drafts_mut()
                .filter(|drafts| drafts.is_pending(splat_content::recovery::key::PACKAGE_CHOICES))
                .and_then(|drafts| drafts.campaign())
        });
        app.campaigns.set_selection_draft(selection_draft);
        let activated = ctx
            .get(splat_content_ui::requests::WINDOW_ACTIVATED)
            .is_some();
        app.poll_background(ctx);
        let modal = app.window_dialog_open();
        app.sync_party(ctx);
        app.sessions.on_page = app.page == Page::Sessions;
        app.sessions.modal = modal;
        // The pages' own polls (their GPUI state follows the app's).
        pages::canvas::poll(self, activated);
        pages::poll(self, window, cx);
        let Self { app, ctx, .. } = self;
        ctx.begin_pass();
        if app.notes_gave_way && !app.lookup.open {
            app.notes_gave_way = false;
            app.sessions.notes_come_back();
        }
        app.add_tracker_act_to_timeline();
        // A pressed dice number: the run rolls it, or it is a preview.
        app.route_rolls(ctx);
        let preview = app.number_preview().map(|roll| roll.detail.as_str());
        let live = app
            .encounters
            .run()
            .filter(|_| app.page == Page::Run)
            .and_then(|run| run.card_roll());
        kit::roll_link::show(ctx, preview, live);
        app.route(ctx);
        if app.follow_page_change() == Some(Page::Screen) {
            pages::screen::tiles_hidden(self, &pages::screen::Left::All);
        }
        // After the routing above, which can change what a reader shows.
        pages::end_heading_asks(self);
        let Self { app, ctx, .. } = self;
        if matches!(app.close_state, CloseState::AfterApply(_)) {
            if app.campaign_content.applying() {
                ctx.request_repaint();
            } else if !applied {
                // Stay at the result, including partial writes and worker failures.
                app.close_state = CloseState::Open;
                app.page = Page::Campaign;
                app.set_campaign_tab(CampaignTab::Packages);
                cx.notify();
            } else if crate::unsaved::CloseReview::finish_wait(self)
                || self.should_close(window, cx)
            {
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

    /// Save what this computer remembers, when it changed. A drag (a splitter's) writes the file
    /// once, when it ends, and not on each frame of it.
    fn remember(&mut self, cx: &App) {
        if cx.has_active_drag() {
            return;
        }
        let mut now = self.app.ui_state_now(kit::edge::column_widths(cx));
        now.windows = self.windows.clone();
        const RETRY: Duration = Duration::from_secs(5);
        if let Some(StateRetry::First(at) | StateRetry::Repeated(at)) = self.state_retry
            && let Some(left) = RETRY.checked_sub(at.elapsed())
        {
            self.ctx.request_repaint_after(left);
            return;
        }
        if self.app.ui_store.save(&now) {
            self.state_retry = None;
        } else {
            let at = std::time::Instant::now();
            self.state_retry = Some(if self.state_retry.is_some() {
                StateRetry::Repeated(at)
            } else {
                StateRetry::First(at)
            });
            self.ctx.request_repaint_after(RETRY);
        }
    }

    /// The side panel beside the page, when one is open: Lookup, or the session's notes (not on
    /// the Session page, which has the note itself). Lookup shares space with creature search
    /// beside an encounter or group. A dragged width takes precedence over either default.
    fn side_column(&self, window: &Window, room: gpui::Pixels) -> Option<kit::EdgeColumn> {
        let key = if self.app.lookup.place() == crate::lookup::Place::Panel {
            kit::edge::LOOKUP
        } else if self.app.sessions.notes_open && self.app.page != Page::Sessions {
            kit::edge::NOTES
        } else {
            return None;
        };
        Some(self.panel_column(window, room, key))
    }

    fn panel_column(
        &self,
        window: &Window,
        room: gpui::Pixels,
        key: kit::edge::ColumnId,
    ) -> kit::EdgeColumn {
        let natural = pages::encounters::lookup_width(self, room)
            .or_else(|| pages::library::lookup_width(self, room))
            .unwrap_or_else(|| {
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
    }

    /// Keep the reference panel with the notebook on a wide display. Allow both
    /// side columns their full drag range and a pair of readable drafts between.
    /// A canvas can use the whole window, as can the draft with Lookup closed.
    fn work_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        let room = window.viewport_size().width - self.rail_width(window, cx);
        if let Some(limit) = pages::encounters::work_limit(self) {
            room.min(limit)
        } else if self.app.page == Page::Sessions
            && self.app.lookup.place() == crate::lookup::Place::Panel
            && self.app.sessions.gv_left_panel() != (crate::sessions::page::Panel::Canvas, true)
        {
            room.min((theme::PANEL_DRAG_MAX_WIDTH + theme::READER_MEASURE + M + theme::L) * 2.)
        } else {
            room
        }
    }

    /// Include the saved drag even while Lookup is closed.
    fn lookup_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        let room = self.work_width(window, cx);
        self.panel_column(window, room, kit::edge::LOOKUP)
            .width(room, cx)
    }

    /// The rail's width now: worked out from the page shown and the DM's dragged widths at each
    /// call, never kept, so a draw and an event read the same width from the same state.
    pub fn rail_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        rail::width(window, cx)
    }

    /// The side panel's width now (its border included), or `None` with no panel open: worked
    /// out from the panels' state at each call (`side_column`), so an event after Ctrl+K opened
    /// Lookup reads the panel open, before any frame draws it.
    pub fn side_width(&self, window: &Window, cx: &App) -> Option<gpui::Pixels> {
        let room = self.work_width(window, cx);
        self.side_column(window, room)
            .map(|column| column.width(room, cx))
    }

    /// The page's own width: the window less the rail, the side panel and the page's sides. One
    /// rule for every page that lays out by its width, and for every event that reads it.
    pub fn page_width(&self, window: &Window, cx: &App) -> gpui::Pixels {
        self.work_width(window, cx) - self.side_width(window, cx).unwrap_or_default() - M * 2.0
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
        pages::trackers::toggle(self);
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

    /// Ctrl+S, with one owner for the whole window, side panels before the page: nothing
    /// under a modal (the close prompt, the copy dialog, a kit dialog or menu); the Notes panel's
    /// note when it has the keyboard; a DM screen tile's note when it has the keyboard
    /// (`screen::save_key`); a world entry's text when it has the keyboard
    /// (`world::reader::text_save_key`); Lookup's own fields (`world::reader::lookup_save_key`).
    /// Only outside the panels can the page save (`pages::save_key`). A form's
    /// keyboard context decides both the hint and the target.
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

    /// A raised layer owns Escape. Give the page's active edit the next step. Otherwise the
    /// panel may close, unless its own editor, a form or the run footer has a step to leave.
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
        let note = window
            .context_stack()
            .iter()
            .find(|ctx| ctx.contains("NoteEditor"))
            .map(|ctx| ctx.contains("NoteEscaped"));
        if note == Some(false) {
            return false;
        }
        if note.is_none() && self.page_field_beside_panel(window, cx) {
            return false;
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
        // Leave the focused session form before closing Lookup.
        if app.page == Page::Sessions && pages::sessions::editing_field(window) {
            return false;
        }
        let view_takes_escape = if app.lookup.on_trackers() {
            // Escape ends a typed amount, not Lookup (the field loses focus).
            let here = crate::trackers::view::AskedIn::Trackers;
            if app.trackers.asking(&here).is_some() {
                app.trackers.end_asking(&here, false);
                cx.notify();
                return true;
            }
            false
        } else {
            if app.lookup.drawn() && !app.lookup.reader.link_choices().is_empty() {
                app.lookup.reader.drop_choice();
                cx.notify();
                return true;
            }
            app.lookup.reader.takes_escape()
        };
        if app.lookup.place() == crate::lookup::Place::Tile && app.lookup.cancel_accept() {
            cx.notify();
            return true;
        }
        // Lookup in its tile is not closed by Escape: a tile stays.
        if app.lookup.place() == crate::lookup::Place::Panel
            && !view_takes_escape
            && !(app.page == Page::Library && app.library.form != crate::library::Form::Closed)
        {
            app.lookup.close();
            cx.notify();
            return true;
        }
        app.page == Page::Party && !view_takes_escape && pages::party::escape(self, window, cx)
    }

    fn page_field_beside_panel(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            && kit::field::typing(window)
            && ((self.app.sessions.notes_open && self.app.page != Page::Sessions)
                || self.app.lookup.place() == crate::lookup::Place::Panel)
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
            return (gallery::render(self, window, cx).into_any_element(), false);
        }
        #[cfg(test)]
        if let Some(preview) = pages::reader::render_preview(self, window, cx) {
            return (preview, false);
        }
        if self.app.content_page().is_none() {
            return (self.no_campaign(cx), false);
        }
        let page = match self.app.page {
            Page::Settings => self.settings_page(window, cx),
            Page::Campaign => self.campaign_page(window, cx),
            _ => pages::render_page(self, window, cx),
        };
        (page, true)
    }

    fn add_campaign_in_settings(&mut self, cx: &mut Context<Self>) {
        self.app.campaigns.focus_add();
        self.app.settings_tab = crate::SettingsTab::Account;
        self.show_page(Page::Settings, cx);
    }

    /// A page that needs a campaign, with none open: the page's purpose line, what a campaign is
    /// (no campaign yet, as at the first launch) or that none is open. Add and Open both
    /// keep the current page. The Library works without a campaign.
    fn no_campaign(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let page = self.app.page;
        let no_campaigns = self.app.campaigns.all().is_empty();
        let library = kit::Button::quiet("no-campaign-library", "Open the Library")
            .icon(icons::LIBRARY)
            .on_click(cx.listener(|root, _, _, cx| root.show_page(Page::Library, cx)));
        let action = if no_campaigns {
            let connect = (self.app.settings.account() == crate::settings::Account::NotConnected)
                .then(|| {
                    kit::Button::quiet("no-campaign-connect", "Connect to D&D Beyond")
                        .opens_form()
                        .on_click(cx.listener(|root, _, window, cx| root.open_account(window, cx)))
                });
            v_flex()
                .w_full()
                .gap(theme::L)
                .child(pages::settings::render_add_campaign_form(self, cx))
                .child(kit::empty::steps(std::iter::once(library).chain(connect)))
                .into_any_element()
        } else {
            let first = kit::Button::primary(
                "no-campaign-action",
                self.app.campaigns.switcher_label().to_owned(),
            )
            .on_click(|_, window, cx| kit::menu::open_popup("active-campaign", window, cx));
            kit::empty::steps([first, library]).into_any_element()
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
                action,
            ))
            .into_any_element()
    }

    pub(crate) fn open_account(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.app.settings_tab = SettingsTab::Account;
        pages::settings::open_connect(self);
        self.show_page(Page::Settings, cx);
    }

    /// Settings shares the shell’s page header and tab keys.
    fn settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = match self.app.settings_tab {
            SettingsTab::Account => 0,
            SettingsTab::Recording => 1,
        };
        let tabs = kit::Segmented::new(
            "settings-tabs",
            [SettingsTab::Account, SettingsTab::Recording].map(SettingsTab::label),
            tab,
        )
        .on_select(crate::gui::kit::on_edit(cx, |root, index: &usize| {
            root.app.settings_tab = match index {
                0 => SettingsTab::Account,
                _ => SettingsTab::Recording,
            };
        }));
        let (body, reload) = match self.app.settings_tab {
            SettingsTab::Recording => (pages::settings::render_recording(self, window, cx), None),
            SettingsTab::Account => (
                pages::settings::render_account(self, window, cx),
                pages::settings::campaign_list::reload(self, cx),
            ),
        };
        kit::tabs::scope(v_flex(), "settings-tabs")
            .size_full()
            .child(kit::title::with_reload(
                "Settings",
                None,
                vec![pages::settings::preferences(cx).into()],
                reload,
            ))
            .child(tabs)
            .child(kit::rule())
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// This computer’s touchpad speed and a place to try the change.
    fn touchpad_control(&self, cx: &mut Context<Self>) -> AnyElement {
        let choice = kit::Dropdown::keyed(
            "touchpad-speed",
            "Scrolling speed",
            crate::touchpad::TouchpadSpeed::ALL,
            Some(self.app.touchpad_speed),
        )
        .width(theme::CONTROL_HEIGHT * 4.0)
        .on_select(
            cx.listener(|root, speed: &crate::touchpad::TouchpadSpeed, _, cx| {
                root.app.touchpad_speed = *speed;
                cx.notify();
            }),
        );
        let sample = v_flex().children(
            (1..=50).map(|n| kit::secondary_text(format!("Sample row {n}")).py(theme::XS)),
        );
        v_flex()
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
            .child(kit::rule())
            .child(kit::target(
                div()
                    .h(theme::CONTROL_HEIGHT * 6.0)
                    .child(kit::scroll::scroll_column("touchpad-sample-list", sample)),
                "Touchpad sample",
            ))
            .max_w(theme::READER_MEASURE)
            .into_any_element()
    }

    /// The Campaign page: its header (`Open campaign entries`) and tabs are the
    /// shell's; each tab's body is the Campaigns page area's.
    fn campaign_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entries = kit::Button::quiet("campaign-entries", "Open campaign entries")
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
            [
                CampaignTab::Packages,
                CampaignTab::RunSettings,
                CampaignTab::Link,
            ]
            .map(CampaignTab::label),
            tab,
        )
        .on_select(crate::gui::kit::on_edit(cx, |root, index: &usize| {
            root.app.set_campaign_tab(match index {
                0 => CampaignTab::Packages,
                1 => CampaignTab::RunSettings,
                _ => CampaignTab::Link,
            });
        }));
        let (body, reload) = match self.app.campaign_tab() {
            CampaignTab::Packages => pages::campaigns::render_packages(self, window, cx),
            CampaignTab::RunSettings => (
                pages::campaigns::render_run_settings(self, window, cx),
                None,
            ),
            CampaignTab::Link => (pages::campaigns::render_link(self, window, cx), None),
        };
        // Preparing Packages refreshes its counts after an edit or a load.
        let mut actions = vec![entries.into()];
        if self.app.campaign_tab() == CampaignTab::Packages {
            actions.push(kit::secondary_text(self.app.campaign_content.context()).into());
        }
        kit::tabs::scope(v_flex(), "campaign-tabs")
            .size_full()
            .child(kit::title::with_reload("Campaign", None, actions, reload))
            .child(tabs)
            .child(kit::gap(theme::XS))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

fn press_undo(
    event: &gpui::KeyDownEvent,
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
    let c = colors();
    div()
        .capture_any_mouse_down(|_, window, cx| kit::pane_step::before_press(window, cx))
        .relative()
        .size_full()
        .bg(c.page)
        .text_color(c.text)
        // The fallbacks every element inherits (a field's words too).
        .font(theme::font(
            theme::family::UI,
            gpui::FontWeight::NORMAL,
            gpui::FontStyle::Normal,
        ))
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
        let panels_inert = self.app.window_dialog_open();
        // Read the Session party bar before the header draws its Show party action.
        let strip = pages::run::strip_height(self)
            .map(|height| pages::run::render_strip(self, height, window, cx));
        let party_bar = pages::party::render_bar(self, window, cx);
        pages::sessions::prepare_banner(self);
        // One panel beside the page at a time: Lookup, or the session's notes.
        let side_room = self.work_width(window, cx);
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
        self.pages.save = pages::save::Focus::read(self, window, cx);
        let page = self.page_area(window, cx);
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(c.page)
            .children(strip)
            .child(
                flex_row()
                    .flex_1()
                    .min_h_0()
                    .max_w(side_room)
                    .child(page)
                    .children(side.zip(side_column).map(|(side, column)| {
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
                    })),
            )
            // Starting play (including Record) must not shift the note or its controls.
            .children(party_bar)
            // The session banner sits at the bottom, so it never moves `Next turn` under a
            // pointer parked on it (`Sessions::banner`).
            .children(pages::screen::pin_footer(self, window, cx))
            .children(self.file_notice(cx))
            .children(pages::sessions::render_banner(self, window, cx));
        // After the page drew: its list answered its search, so the place is what was shown.
        places::observe(self);
        self.expire_draft_results();
        let rail = rail::render(self, window, cx);
        links::saved_name(self, window, cx);
        let dialogs = [
            pages::trackers::history::dialog(self, window, cx),
            pages::screen::placement::dialog(self, window, cx),
            pages::sessions::recording_preview(self, window, cx),
            self.review_dialog(window, cx),
            self.app
                .copy_dialog
                .is_some()
                .then(|| pages::library::render_copy_dialog(self, window, cx)),
            match self.app.close_state {
                CloseState::AfterApply(_) => Some(close::waiting(window, cx)),
                CloseState::Prompt(_) => Some(close::prompt(self, window, cx)),
                CloseState::Open => None,
            },
        ];
        window_surface()
            .id("splat-root")
            .key_context("SplatRoot")
            // A press that no control took (the rail's or a side panel's blank room) gives the
            // keyboard to the page area, as a press on the page's blank room does: the page area
            // is the one place of the keyboard with no control (`focus`).
            // Outside a menu, only a press on another trigger can do more than dismiss it.
            .capture_any_mouse_down({
                let cards = self.cards.clone();
                let ctx = self.ctx.clone();
                move |event, window, cx| {
                    kit::roll_link::dismiss(&ctx, window);
                    // A press outside the card ends it.
                    kit::link_card::pressed(&cards, window, cx);
                    if kit::menu::press_outside(event.position, event.button, window, cx) {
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
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(keys::toggle_keys))
            .on_action(
                cx.listener(|root, _: &ToggleRolls, window, cx| {
                    live_rolls::toggle(root, window, cx)
                }),
            )
            .on_action(cx.listener(keys::quit))
            .on_action(cx.listener(keys::open_settings))
            .on_action(cx.listener(keys::stop_recording))
            .on_action(cx.listener(keys::open_page))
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
            .when(self.app.page == Page::Screen, |root| {
                let alt = window.modifiers().alt;
                root.on_modifiers_changed(move |event, window, _| {
                    if event.modifiers.alt != alt {
                        window.refresh();
                    }
                })
            })
            // A field without an Escape action can still yield focus to the page.
            // The next Escape can then close the panel.
            .on_key_down(cx.listener(|root, event, window, cx| {
                if keys::is(keys::AppKey::Escape, event, cx)
                    && root.page_field_beside_panel(window, cx)
                    && !window
                        .context_stack()
                        .iter()
                        .any(|ctx| ctx.contains("NoteEditor"))
                {
                    window.focus(&root.focus, cx);
                    cx.stop_propagation();
                }
            }))
            // The run's letters while the keyboard is beside the run page (Lookup's entry).
            .on_key_down(pages::run::key_listener(cx, pages::run::KeySource::Beside))
            .on_key_down(cx.listener(Self::undo_key))
            .capture_key_up(|event, window, cx| kit::undo_key::key_up(event, window, cx))
            .flex()
            .flex_row()
            // First, so a touchpad's scroll is at the chosen speed before anything sees it.
            .child(touchpad::listener(self.app.touchpad_speed))
            .child(clock_on_press(self.ctx.clone()))
            .child(rail::column(window).render(
                window.viewport_size().width,
                rail.when(panels_inert, |rail| rail.opacity(0.6)),
                window,
                cx,
            ))
            .child(main)
            .children(keys::layer(self, window, cx))
            .children(live_rolls::layer(self, window, cx))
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
