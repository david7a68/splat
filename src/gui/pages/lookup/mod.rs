//! Lookup, the search panel beside any page. Ctrl+K goes to its search, and Escape closes it.
mod entry;
pub(crate) mod panel;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::memo::Revision;
use crate::gui::{SplatRoot, kit};
use crate::history::Step;
use crate::lookup::panel_view::{Results, Showing};
use crate::lookup::{Lookup, SearchFocus, Written, WrittenIn};
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    NavigationDirection, ParentElement, Styled, Window, actions, div,
};

actions!(lookup, [Back, Forward,]);

#[derive(Default)]
pub struct State {
    campaign: Option<uuid::Uuid>,
    pub(crate) keep_open: bool,
    pub(crate) jump: crate::gui::pages::world::reader::Jump,
    pub(crate) panel_focus: Option<FocusHandle>,
    /// The keyboard was in Lookup when it drew.
    had_keyboard: bool,
    pub(super) result_keys: kit::KeyList,
    result_index: Option<Results>,
    pub(super) recent_keys: kit::KeyList,
    pub(super) expanded_recent: Option<Showing>,
    pub(crate) written: Option<WrittenView>,
    written_read: Option<crate::sessions::page::WrittenRead>,
    written_scrolls: Vec<((WrittenIn, u64), gpui::ScrollHandle)>,
    undo_scope: Option<kit::UndoScope>,
}

impl State {
    pub(crate) fn undo_scope(&self) -> kit::UndoScope {
        self.undo_scope.clone().unwrap_or_else(panel_scope)
    }
}

fn panel_scope() -> kit::UndoScope {
    kit::UndoScope::new("lookup-panel")
}

/// The open session note or event: its scroll position, and the lines that the search finds.
pub(crate) struct WrittenView {
    key: (WrittenIn, u64, Revision, String),
    pub(crate) scroll: gpui::ScrollHandle,
    excerpt: Option<kit::markdown::Excerpt>,
    lines: Vec<(gpui::SharedString, String, usize)>,
    long: bool,
    first: Option<std::ops::Range<usize>>,
}

impl WrittenView {
    fn of<'a>(state: &'a mut State, lookup: &Lookup, note: &Written, query: &str) -> &'a mut Self {
        use crate::matching::{MATCH_LINE_WIDTH, cut_around, find_ignoring_case, first_found};
        let visit = (note.place.clone(), lookup.here.seen.passage);
        let key = (
            visit.0.clone(),
            visit.1,
            lookup.written_revision(),
            query.to_owned(),
        );
        if state.written.as_ref().is_some_and(|view| view.key != key) {
            state.written = None;
        }
        let scrolls = &mut state.written_scrolls;
        state.written.get_or_insert_with(|| {
            let visible = note.visible_words();
            let terms = crate::matching::search_terms(query, false);
            let (mut offset, mut first) = (0, None);
            let lines = visible.split_inclusive('\n').zip(note.text.lines());
            let lines = lines.filter_map(|(line, source)| {
                let start = offset;
                offset += line.len();
                let line = line.trim_end_matches('\n');
                let hit = first_found(line, &terms)?;
                let word = line[hit.clone()].to_owned();
                first.get_or_insert_with(|| {
                    let at = source.as_ptr() as usize - note.text.as_ptr() as usize;
                    crate::world::Passage::match_bytes(&note.text, at..at + source.len(), &word)
                });
                let earlier = find_ignoring_case(&visible, 0..start + hit.start, &word).len();
                let shown = cut_around(line, hit.start, MATCH_LINE_WIDTH);
                Some((shown.into(), word, earlier))
            });
            Self {
                lines: lines.take(3).collect(),
                key,
                scroll: super::world::reader::recent(scrolls, visit, 32, Default::default),
                excerpt: None,
                long: note.text.lines().nth(12).is_some()
                    || note.text.len() > 12 * MATCH_LINE_WIDTH,
                first,
            }
        })
    }
}

pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.lookup.panel_focus = Some(cx.focus_handle());
}

pub(crate) fn has_keyboard(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.pages
        .lookup
        .panel_focus
        .as_ref()
        .is_some_and(|focus| focus.contains_focused(window, cx))
}

pub(crate) fn press_step(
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

/// The control with the keyboard left the window. When it was Lookup's, the control behind a
/// closed form or what Lookup shows in its place takes the keyboard, so no key falls through to the
/// page behind.
pub(crate) fn keeps_lost_focus(
    root: &mut SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<FocusHandle> {
    if kit::menu::any_open(window, cx)
        || !std::mem::take(&mut root.pages.lookup.had_keyboard)
        || !root.app.lookup.drawn()
    {
        return None;
    }
    if let Some(control) = root.pages.lookup.jump.back(window) {
        return Some(control);
    }
    cx.notify();
    if root.app.lookup.on_trackers() {
        root.pages.trackers.resume.set(true);
        return root.pages.lookup.panel_focus.clone();
    }
    shown_focus(root)
}

/// The keyboard for what Lookup shows, which takes it when it draws.
pub(crate) fn shown_focus(root: &mut SplatRoot) -> Option<FocusHandle> {
    root.app.lookup.focus_search = SearchFocus::Reader;
    root.pages.lookup.panel_focus.clone()
}

/// The keyboard goes to what Lookup shows. The answer is what the search or the card does next.
fn focus_shown(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> SearchFocus {
    let lookup = &root.app.lookup;
    if lookup.results_shown() && lookup.match_count() > 0 {
        root.pages.lookup.result_keys.focus(window, cx);
        return SearchFocus::Keep;
    }
    match lookup.showing() {
        Showing::Entry(_) | Showing::Written(_) => focus_reader(root, window, cx),
        Showing::Generated => return SearchFocus::Reader,
        Showing::Choice | Showing::Nothing => return SearchFocus::Selected,
    }
    SearchFocus::Keep
}

fn focus_reader(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if !root.app.lookup.on_trackers()
        && matches!(
            root.app.lookup.showing(),
            Showing::Entry(_) | Showing::Written(_)
        )
    {
        root.pages.lookup.jump.find.focus_reader(window, cx);
    }
}

pub(crate) fn poll(root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>) {
    let app = &mut root.app;
    let campaign = app.lookup.campaign().map(|campaign| campaign.id);
    if campaign != root.pages.lookup.campaign {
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

pub(crate) fn reading(root: &SplatRoot) -> Option<uuid::Uuid> {
    let lookup = &root.app.lookup;
    let reads = matches!(lookup.showing(), Showing::Entry(_));
    let id = lookup.current_id()?;
    (reads && lookup.drawn() && !lookup.on_trackers()).then_some(id)
}

pub(crate) fn render_panel(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.lookup.undo_scope = Some(panel_scope());
    note_keyboard(root, window, cx);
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

pub(crate) fn in_tile(
    root: &mut SplatRoot,
    host: Option<panel::Host>,
    (width, scope): (gpui::Pixels, kit::UndoScope),
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.lookup.undo_scope = Some(scope);
    note_keyboard(root, window, cx);
    let body = match host {
        None => super::trackers::render_view(root, Some(width), window, cx),
        Some(host) => panel::view(root, host, width, window, cx),
    };
    frame(root, body, true, cx)
}

fn note_keyboard(root: &mut SplatRoot, window: &Window, cx: &gpui::App) {
    root.pages.lookup.had_keyboard = has_keyboard(root, window, cx);
}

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
