//! Lookup, the search panel beside any page. Ctrl+K opens it, gives it the keyboard while it is
//! open and the keyboard is elsewhere, and closes it from inside;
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

actions!(lookup, [Back, Forward,]);

#[derive(Default)]
pub struct State {
    campaign: Option<uuid::Uuid>,
    pub(crate) keep_open: bool,
    pub(crate) jump: crate::gui::pages::world::reader::Jump,
    pub(crate) panel_focus: Option<FocusHandle>,
    pub(super) result_keys: kit::KeyList,
    result_index: Option<panel::ResultIds>,
    pub(super) recent_keys: kit::KeyList,
    pub(super) expanded_recent: Option<crate::lookup::panel_view::Showing>,
    fitted: (i32, std::collections::HashMap<(String, String), String>),
    #[cfg(test)]
    pub(super) measured: usize,
    pub(crate) written: Option<WrittenView>,
    written_read: Option<crate::sessions::page::WrittenRead>,
    written_scrolls: Vec<((crate::lookup::WrittenIn, u64), gpui::ScrollHandle)>,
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

pub(crate) struct WrittenView {
    visit: (crate::lookup::WrittenIn, u64),
    pub(crate) scroll: gpui::ScrollHandle,
    excerpt: Option<kit::markdown::Excerpt>,
    found: crate::design::memo::Memo<crate::design::memo::Revision, Found>,
}

pub(crate) struct Found {
    query: String,
    pub(crate) lines: std::sync::Arc<[(gpui::SharedString, String, usize)]>,
    pub(crate) long: bool,
    first: Option<std::ops::Range<usize>>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static FOUND_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl State {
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

pub(crate) fn init(root: &mut SplatRoot, _window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.pages.lookup.panel_focus = Some(cx.focus_handle());
}

pub(crate) fn back(
    root: &mut SplatRoot,
    _: &Back,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    press_step(root, Step::Back, window, cx);
}

pub(crate) fn forward(
    root: &mut SplatRoot,
    _: &Forward,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    press_step(root, Step::Forward, window, cx);
}

pub(crate) fn has_keyboard(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    root.pages
        .lookup
        .panel_focus
        .as_ref()
        .is_some_and(|focus| focus.contains_focused(window, cx))
}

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
    if !lookup.drawn() || lookup.on_trackers() {
        return None;
    }
    let crate::lookup::panel_view::Showing::Entry(at) = lookup.showing() else {
        return None;
    };
    lookup.index()?.items.get(at).map(|item| item.entry.id)
}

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
