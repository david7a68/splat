//! Lookup, the search panel beside any page. Ctrl+K opens it, gives it the keyboard while it is
//! open and the keyboard is elsewhere, and closes it from inside;
//! Escape closes it (the shell's `Dismiss`); while the keyboard is inside it, Alt+Left and
//! Alt+Right go Back and Forward in its own history. Its acts are `Lookup`'s own
//! (`lookup::view`).
mod entry;
pub(crate) mod panel;
#[cfg(test)]
pub(crate) mod tests;

use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    NavigationDirection, ParentElement, Styled, Window, actions, div,
};

actions!(
    lookup,
    [
        /// Alt+Left inside Lookup: Lookup's Back.
        Back,
        /// Alt+Right: Lookup's Forward.
        Forward,
    ]
);

/// This area's GPUI-only state, kept in `root.pages.lookup`.
#[derive(Default)]
pub struct State {
    campaign: Option<uuid::Uuid>,
    pub(crate) keep_open: bool,
    /// The reader's scroll and its heading jump.
    pub(crate) jump: crate::gui::pages::world::reader::Jump,
    /// The panel's keyboard place: a press in Lookup gives it the keyboard, so its keys
    /// (`init`) reach it, and Back by key and Ctrl+K know whether the keyboard is in Lookup.
    pub(crate) panel_focus: Option<FocusHandle>,
    /// The result list's keys (`kit::Keys`), and their index by the matches it was made for.
    pub(super) result_keys: kit::KeyList,
    result_index: Option<panel::ResultIds>,
    /// The recent entries' keys.
    pub(super) recent_keys: kit::KeyList,
    pub(super) expanded_recent: Option<crate::lookup::panel_view::Showing>,
    /// A pure memo of the result rows' fitted details (`panel::fitted_detail`): by a row's own
    /// words (its title, which takes its room's first part, and its detail), for the rows' room
    /// in whole pixels. A changed detail is a new key, so no row reads another's words; the
    /// memo empties when the room changes.
    fitted: (i32, std::collections::HashMap<(String, String), String>),
    /// Tests only: how many words the result rows measured.
    #[cfg(test)]
    pub(super) measured: usize,
    /// The found note on show (`panel::written`), kept by the note.
    pub(crate) written: Option<WrittenView>,
    written_read: Option<crate::sessions::page::WrittenRead>,
    written_scrolls: Vec<((crate::lookup::WrittenIn, u64), gpui::ScrollHandle)>,
    /// The Undo scope of the place Lookup is drawn in this frame: its tile's, or the side
    /// panel's (`render_panel`, `in_tile`). Lookup's and Trackers' results are in it.
    undo_scope: Option<kit::UndoScope>,
}

impl State {
    /// The Undo scope of the place Lookup was last drawn in (the side panel's before any).
    pub(crate) fn undo_scope(&self) -> kit::UndoScope {
        self.undo_scope.clone().unwrap_or_else(panel_scope)
    }
}

/// The Undo scope of the side panel.
fn panel_scope() -> kit::UndoScope {
    kit::UndoScope::new("lookup-panel")
}

/// The found note on show, by where it lives (`WrittenIn`), not by its place in the found
/// notes: its scroll, and the lines that have the search's words. The side panel and the Lookup
/// tile draw the one view from this state, so the note keeps its reading place when Lookup
/// changes host. A return to a recent note also restores its scroll.
pub(crate) struct WrittenView {
    visit: (crate::lookup::WrittenIn, u64),
    pub(crate) scroll: gpui::ScrollHandle,
    excerpt: Option<kit::markdown::Excerpt>,
    /// The lines that have the words, made once for each reading of the found notes (their
    /// revision, `Lookup::written_revision`) and the search; and whether the note is long enough
    /// to list them.
    found: crate::design::memo::Memo<crate::design::memo::Revision, Found>,
}

pub(crate) struct Found {
    query: String,
    pub(crate) lines: std::sync::Arc<[(gpui::SharedString, String, usize)]>,
    pub(crate) long: bool,
    first: Option<std::ops::Range<usize>>,
}

// The found lines' builds on this thread, for a test that a quiet frame builds none.
#[cfg(test)]
thread_local! {
    pub(crate) static FOUND_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl State {
    /// The view of `note` (of the found notes' reading `notes`), searched for `query`: kept
    /// while it is the note on show.
    pub(crate) fn written_view(
        &mut self,
        note: &crate::lookup::Written,
        notes: crate::design::memo::Revision,
        query: &str,
        passage: u64,
        jump: Option<uuid::Uuid>,
    ) -> (&gpui::ScrollHandle, Option<&kit::markdown::Excerpt>, &Found) {
        if self
            .written
            .as_ref()
            .is_some_and(|view| view.visit.0 != note.place || view.visit.1 != passage)
        {
            self.written = None;
        }
        let view = self.written.get_or_insert_with(|| WrittenView {
            visit: (note.place.clone(), passage),
            scroll: super::world::reader::recent(
                &mut self.written_scrolls,
                (note.place.clone(), passage),
                32,
                gpui::ScrollHandle::new,
            ),
            found: Default::default(),
            excerpt: None,
        });
        if view
            .found
            .get(notes)
            .is_some_and(|found| found.query != query)
        {
            view.found.forget();
        }
        if view.found.get(notes).is_none() {
            view.excerpt = None;
        }
        let found = view.found.get_or(notes, || {
            #[cfg(test)]
            FOUND_LINES.with(|builds| builds.set(builds.get() + 1));
            let visible = note.visible_words();
            let terms = crate::matching::search_terms(query, false);
            let mut offset = 0;
            let mut target = None;
            let lines: Vec<_> = visible
                .split_inclusive('\n')
                .zip(note.text.lines())
                .filter_map(|(raw, source)| {
                    let start = offset;
                    offset += raw.len();
                    let line = raw.trim_end_matches('\n');
                    let first = crate::matching::first_found(line, &terms)?;
                    let word = &line[first.clone()];
                    target.get_or_insert_with(|| {
                        let at = source.as_ptr() as usize - note.text.as_ptr() as usize;
                        crate::world::Passage::match_bytes(&note.text, at..at + source.len(), word)
                    });
                    let before = start + first.start;
                    let occurrence =
                        crate::matching::find_ignoring_case(&visible, 0..before, word).len();
                    Some((
                        gpui::SharedString::from(crate::matching::cut_around(
                            line,
                            first.start,
                            crate::matching::MATCH_LINE_WIDTH,
                        )),
                        word.to_owned(),
                        occurrence,
                    ))
                })
                .take(3)
                .collect();
            Found {
                query: query.to_owned(),
                lines: lines.into(),
                long: note.text.lines().take(13).count() > 12
                    || note.text.len() > 12 * crate::matching::MATCH_LINE_WIDTH,
                first: target,
            }
        });
        if let Some(id) = jump {
            view.excerpt = found
                .first
                .clone()
                .map(|range| kit::markdown::Excerpt::new(id, range, &view.scroll));
        }
        (&view.scroll, view.excerpt.as_ref(), found)
    }
}

/// Once, when the root is built. Alt+Left and Alt+Right are Lookup's only while the keyboard is
/// inside it: the app's key table binds them to `Back` and `Forward` in the `Lookup` context,
/// which the panel's frame and the DM screen's Lookup tile hold, and the root takes the action
/// (`back`). Elsewhere the keys reach the window's history (`gui::places`).
pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.lookup.panel_focus = Some(cx.focus_handle());
}

/// Alt+Left inside Lookup (the side panel, or the DM screen's Lookup tile): Lookup's Back.
pub(crate) fn back(
    root: &mut SplatRoot,
    _: &Back,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    press_step(root, Step::Back, window, cx);
}

/// Alt+Right inside Lookup: Lookup's Forward.
pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    press_step(root, Step::Forward, window, cx);
}

/// Whether the keyboard is inside Lookup's frame (the side panel, or its view in the tile).
pub(crate) fn has_keyboard(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.pages
        .lookup
        .panel_focus
        .as_ref()
        .is_some_and(|focus| focus.contains_focused(window, cx))
}

/// A step of Lookup's own history, by key inside it or by a side button over it.
pub(super) fn press_step(
    root: &mut SplatRoot,
    step: Step,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if !root.modal_open(window, cx) {
        if !root.app.lookup.can_return_to_tab()
            || !matches!(step, Step::Back)
            || !super::screen::return_to_tab(root, window, cx)
        {
            let inside = has_keyboard(root, window, cx) && root.app.lookup.can_step(step);
            root.app.lookup.go(step);
            if inside {
                focus_reader(root, window, cx);
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

fn focus_reader(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    use crate::lookup::panel_view::Showing;
    if !root.app.lookup.on_trackers()
        && matches!(
            root.app.lookup.showing(),
            Showing::Entry(_) | Showing::Written(_)
        )
    {
        root.pages.lookup.jump.find.focus_reader(window, cx);
    }
}

/// Once per frame, before anything draws. Refresh only changed session and event words.
pub(crate) fn poll(root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>) {
    let app = &mut root.app;
    let campaign = app.lookup.campaign().map(|campaign| campaign.id);
    if campaign != root.pages.lookup.campaign {
        // Two campaigns may use the same ids. Keep only the window's panel focus handle.
        root.pages.lookup = State {
            campaign,
            panel_focus: root.pages.lookup.panel_focus.take(),
            ..Default::default()
        };
        root.pages.trackers = Default::default();
    }
    if !app.lookup.open {
        root.pages.lookup.keep_open = false;
    }
    app.sessions.follow_written(
        &app.timeline,
        &mut app.lookup,
        &mut root.pages.lookup.written_read,
    );
}

/// The entry the panel shows in its reader, from Lookup's state (`pages::end_heading_asks`):
/// none while it is closed, on Trackers, or shows a found note, a session's text, the held NPC's
/// card or nothing.
pub(crate) fn reading(root: &SplatRoot) -> Option<uuid::Uuid> {
    let lookup = &root.app.lookup;
    if !lookup.drawn() || lookup.on_trackers() {
        return None;
    }
    let crate::lookup::panel_view::Showing::Entry(at) = lookup.showing() else {
        return None;
    };
    lookup.index()?.items.get(at).map(|item| item.entry.id)
}

/// Lookup's panel while `root.app.lookup.open` (`Lookup::show`). The shell gives it the side
/// panel's width; Trackers is a view of it (`super::trackers::render_view`).
pub(crate) fn render_panel(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.lookup.undo_scope = Some(panel_scope());
    let body = if root.app.lookup.on_trackers() {
        super::trackers::render_view(root, None, window, cx)
    } else {
        let width = root
            .side_width(window, cx)
            .unwrap_or(crate::gui::theme::PANEL_MIN_WIDTH)
            - crate::gui::theme::M * 2.0;
        panel::view(root, panel::Host::Panel, width, window, cx)
    };
    frame(root, body, false, cx)
}

/// Lookup in the DM screen's Lookup tile, `width` wide: Trackers while it is the view (`host`
/// is then `None`), else Lookup's view in `host`. The same frame as the panel's.
pub(crate) fn in_tile(
    root: &mut SplatRoot,
    host: Option<panel::Host>,
    (width, scope): (gpui::Pixels, kit::UndoScope),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.lookup.undo_scope = Some(scope);
    let body = match host {
        None => super::trackers::render_view(root, Some(width), window, cx),
        Some(host) => panel::view(root, host, width, window, cx),
    };
    frame(root, body, true, cx)
}

/// Where Lookup takes its input, on `area`, the outermost element of its place: the side
/// panel's frame, or the DM screen's whole Lookup tile, title included. Its keys' context and
/// the mouse's side buttons go on together, by this one function, so over the same area the keys
/// (while the keyboard is inside) and the buttons step Lookup, and go no further.
///
/// The area is also the Undo surface of `scope`, the place's (`kit::UndoScope::surface_in`).
pub(crate) fn takes_input(
    area: gpui::Stateful<gpui::Div>,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    scope
        .surface_in(area, "Lookup")
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|root, _, window, cx| press_step(root, Step::Back, window, cx)),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|root, _, window, cx| press_step(root, Step::Forward, window, cx)),
        )
}

/// Lookup's frame in either place: it tracks Lookup's keyboard place, so a press in it gives it
/// the keyboard. In the side panel it is where Lookup takes its input; in the tile the tile is.
fn frame(
    root: &SplatRoot,
    body: AnyElement,
    in_tile: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut panel = div().id("lookup-panel").size_full();
    if let Some(focus) = &root.pages.lookup.panel_focus {
        panel = panel.track_focus(focus);
    }
    if !in_tile {
        panel = takes_input(panel, &panel_scope(), cx);
    }
    panel.child(body).into_any_element()
}
