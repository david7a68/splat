//! Lookup, the search panel beside any page. Ctrl+K opens and closes it;
//! Escape closes it (the shell's `Dismiss`); Alt+Left and Alt+Right go Back and Forward. Its
//! acts are `Lookup`'s own (`lookup::view`).
mod entry;
pub(crate) mod panel;
#[cfg(test)]
pub(crate) mod tests;

use crate::Page;
use crate::gui::SplatRoot;
use crate::history::Step;
use gpui::{
    AnyElement, App, Context, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
    MouseButton, NavigationDirection, ParentElement, Styled, Window, actions, div,
};

actions!(
    lookup,
    [
        /// Alt+Left: Lookup's Back, unless the Library page has the keyboard.
        Back,
        /// Alt+Right: Lookup's Forward.
        Forward,
    ]
);

/// This area's GPUI-only state, kept in `root.pages.lookup`.
#[derive(Default)]
pub struct State {
    /// The reader's scroll and its heading jump.
    pub(crate) jump: crate::gui::pages::world::reader::Jump,
    /// The panel's keyboard place, so Back by key knows whether the keyboard is in Lookup.
    pub(crate) panel_focus: Option<FocusHandle>,
    /// The keyboard place of the search field on screen, Lookup's or Trackers' in its place
    /// (`search_field`), so Ctrl+K knows whether the keyboard is in it.
    search_keyboard: crate::gui::kit::FocusSlot,
    /// The result list's scroll, which follows the row an arrow key chose.
    pub(super) results_scroll: gpui::UniformListScrollHandle,
    /// A pure memo of the result rows' fitted details (`panel::fitted_detail`): by a row's own
    /// words (its title, which takes its room's first part, and its detail), for the rows' room
    /// in whole pixels. A changed detail is a new key, so no row reads another's words; the
    /// memo empties when the room changes.
    fitted: (i32, std::collections::HashMap<(String, String), String>),
    /// Tests only: how many words the result rows measured.
    #[cfg(test)]
    measured: usize,
    /// The found note on show (`panel::written`), kept by the note.
    pub(crate) written: Option<WrittenView>,
}

/// The found note on show, by where it lives (`WrittenIn`), not by its place in the found
/// notes: its scroll, and the lines that have the search's words. The side panel and the Lookup
/// tile draw the one view from this state, so the note keeps its reading place when Lookup
/// changes host. Another found note ends it.
pub(crate) struct WrittenView {
    place: crate::lookup::WrittenIn,
    pub(crate) scroll: gpui::ScrollHandle,
    /// The lines that have the words, made once for each reading of the found notes (their
    /// revision, `Lookup::written_revision`) and the search; and whether the note is long enough
    /// to list them.
    found: crate::design::memo::Memo<crate::design::memo::Revision, Found>,
}

pub(crate) struct Found {
    query: String,
    pub(crate) lines: std::sync::Arc<[gpui::SharedString]>,
    pub(crate) long: bool,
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
    ) -> (&WrittenView, &Found) {
        if self
            .written
            .as_ref()
            .is_none_or(|view| view.place != note.place)
        {
            self.written = Some(WrittenView {
                place: note.place.clone(),
                scroll: gpui::ScrollHandle::new(),
                found: Default::default(),
            });
        }
        let view = self.written.as_mut().expect("made above");
        if view
            .found
            .get(notes)
            .is_some_and(|found| found.query != query)
        {
            view.found.forget();
        }
        view.found.get_or(notes, || {
            #[cfg(test)]
            FOUND_LINES.with(|builds| builds.set(builds.get() + 1));
            let lines: Vec<gpui::SharedString> = note
                .text
                .lines()
                .filter(|line| !query.is_empty() && line.to_lowercase().contains(query))
                .take(3)
                .map(|line| {
                    line.trim_start_matches(['#', '-', '*', ' '])
                        .to_owned()
                        .into()
                })
                .collect();
            Found {
                query: query.to_owned(),
                lines: lines.into(),
                long: note.text.lines().count() > 12,
            }
        });
        let view = self.written.as_ref().expect("made above");
        let found = view.found.get(notes).expect("made above");
        (view, found)
    }
}

/// Once, when the root is built. Alt+Left and Alt+Right are the root's, so they reach Lookup
/// from any page; the Library binds them in its own, deeper context first.
pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    cx.bind_keys([
        KeyBinding::new("alt-left", Back, Some("SplatRoot")),
        KeyBinding::new("alt-right", Forward, Some("SplatRoot")),
    ]);
    root.pages.lookup.panel_focus = Some(cx.focus_handle());
}

/// Whether the keyboard is in a search field of Lookup: its own, or Trackers' in its place.
pub(crate) fn search_focused(root: &SplatRoot, window: &Window, _: &App) -> bool {
    root.pages.lookup.search_keyboard.has_keyboard(window)
}

/// Lookup's search field and Trackers' both pass through here, so each tells Ctrl+K the same
/// way whether it has the keyboard.
pub(crate) fn search_field(
    page: &State,
    field: crate::gui::kit::TextField,
) -> crate::gui::kit::TextField {
    field.focus_slot(&page.search_keyboard)
}

/// Alt+Left at the root (`history_input`): Lookup goes Back while it is open, unless the
/// Library page is shown and the keyboard is not in Lookup; then the Library goes Back.
pub(crate) fn back(
    root: &mut SplatRoot,
    _: &Back,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Back, window, cx);
}

/// Alt+Right at the root, as `back`.
pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    step(root, Step::Forward, window, cx);
}

/// A side button over the panel: Lookup's, on any page.
fn press_step(root: &mut SplatRoot, step: Step, cx: &mut Context<SplatRoot>) {
    if !root.modal_open(cx) {
        root.app.lookup.go(step);
        cx.stop_propagation();
        cx.notify();
    }
}

fn step(root: &mut SplatRoot, step: Step, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.modal_open(cx) {
        return;
    }
    let in_panel = root
        .pages
        .lookup
        .panel_focus
        .as_ref()
        .is_some_and(|focus| focus.contains_focused(window, cx));
    if root.app.lookup.drawn() && (root.app.page != Page::Library || in_panel) {
        root.app.lookup.go(step);
    } else if root.app.page == Page::Library {
        match step {
            Step::Back => root.app.library.back(),
            Step::Forward => root.app.library.forward(),
        }
    } else {
        cx.propagate();
        return;
    }
    cx.notify();
}

/// Once per frame, before anything draws: the found notes are read again when the panel opens
/// (`Lookup::wants_written`).
pub(crate) fn poll(root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>) {
    // A press on a result row, or Lookup closing under its field, leaves nothing with the
    // keyboard: the root takes it back in that draw (`SplatRoot::watch_keys`).
    let app = &mut root.app;
    if app.lookup.wants_written() {
        let written = app.sessions.written(&app.timeline);
        app.lookup.set_written(written);
    }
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
    let body = if root.app.lookup.on_trackers() {
        super::trackers::render_view(root, None, window, cx)
    } else {
        panel::render(root, window, cx)
    };
    frame(root, body, cx)
}

/// Lookup in the DM screen's Lookup tile, `width` wide: Trackers while it is the view (`host`
/// is then `None`), else Lookup's view in `host`. The same frame as the panel's.
pub(crate) fn in_tile(
    root: &mut SplatRoot,
    host: Option<panel::Host>,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let body = match host {
        None => super::trackers::render_view(root, Some(width), window, cx),
        Some(host) => panel::view(root, host, width, window, cx),
    };
    frame(root, body, cx)
}

/// Lookup's frame in either place: it tracks Lookup's keyboard place, and the mouse's side
/// buttons over it are Lookup's.
fn frame(root: &SplatRoot, body: AnyElement, cx: &mut Context<SplatRoot>) -> AnyElement {
    // A press in the panel gives it the keyboard, so Alt+Left goes to Lookup beside the
    // Library too; the mouse's side buttons over the panel are Lookup's (`history_input`).
    let mut panel = div().id("lookup-panel").size_full();
    if let Some(focus) = &root.pages.lookup.panel_focus {
        panel = panel.track_focus(focus);
    }
    panel
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|root, _, _, cx| press_step(root, Step::Back, cx)),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|root, _, _, cx| press_step(root, Step::Forward, cx)),
        )
        .child(body)
        .into_any_element()
}
