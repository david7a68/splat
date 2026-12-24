//! Completed actions share the foot of the window. A page still owns its refusals and questions.
use super::{Button, Message, NavItem, layer};
use crate::design::ResultOrder;
use crate::gui::SplatRoot;
use crate::gui::theme::{Density, M, NOTE_MEASURE, S, SCROLL_BAR_WIDTH, XS};
use gpui::{App, Context, FocusHandle, IntoElement, RenderOnce, Task, Window, div, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

struct Line {
    message: Option<Message>,
    dismissed: bool,
    addition: bool,
}

#[derive(Default)]
pub(super) struct Results {
    // Built anew by the visible pages and editors. The stores own every action and its checks.
    lines: RefCell<HashMap<ResultOrder, Line>>,
    beside: Option<gpui::Pixels>,
    newest: ResultOrder,
    shown: Option<Shown>,
    available: Option<ResultOrder>,
}

struct Shown {
    focus: FocusHandle,
    _timer: Task<()>,
    hovered: bool,
    expanded: bool,
}

pub(crate) fn begin(window: &Window, cx: &mut Context<SplatRoot>) {
    let owner = cx.entity_id();
    let layers = layer::of(window, cx);
    layers.root = Some(owner);
    layers.results.lines.get_mut().clear();
    layers.results.beside = None;
}

/// The spare column to the left of an editor, measured from the page's text edge.
pub(crate) fn beside_editor(width: gpui::Pixels, window: &Window, cx: &mut App) {
    if width > gpui::px(0.) {
        layer::of(window, cx).results.beside =
            Some(width - crate::gui::theme::L - SCROLL_BAR_WIDTH);
    }
}

/// Done closes the result of the layout change, leaving its step with the screen.
pub(crate) fn end(order: ResultOrder, window: &mut Window, cx: &mut App) {
    let results = &mut layer::of(window, cx).results;
    if results.available == Some(order) {
        hide(window, cx);
    }
}

pub(super) fn hide(window: &mut Window, cx: &mut App) {
    layer::of(window, cx).results.shown = None;
    window.refresh();
}

/// An action such as removing a pasted picture has no keyboard equivalent. The DM can
/// ask to see the actions that still apply to the open objects, even after the timer.
pub(crate) fn history(window: &Window, cx: &App) -> Option<NavItem> {
    let results = &layer::get(window, cx)?.results;
    results.available.map(|_| {
        NavItem::new(
            "show-results",
            crate::gui::icons::TRACKER_HISTORY,
            "Recent actions",
        )
        .hint("Show recent actions for the items in view")
        .on_click(|_, window, cx| {
            let shown = start(window, cx, true);
            layer::of(window, cx).results.shown = Some(shown);
            window.refresh();
        })
    })
}

pub(crate) fn report(
    cx: &Context<SplatRoot>,
    order: ResultOrder,
    build: impl FnOnce() -> Message,
    dismissed: bool,
) {
    layer::for_root(cx)
        .results
        .collect(order, build, dismissed, false);
}

pub(super) fn addition(
    window: &Window,
    cx: &App,
    order: ResultOrder,
    build: impl FnOnce() -> Message,
) {
    if let Some(layers) = layer::get(window, cx) {
        layers.results.collect(order, build, false, true);
    }
}

impl Results {
    fn collect(
        &self,
        order: ResultOrder,
        build: impl FnOnce() -> Message,
        dismissed: bool,
        addition: bool,
    ) {
        // The owners report ids even when the bar is hidden. Keep no old editor or callback alive.
        let show = order > self.newest
            || self
                .shown
                .as_ref()
                .is_some_and(|shown| shown.expanded || self.available == Some(order));
        self.lines
            .borrow_mut()
            .entry(order)
            .or_insert_with(|| Line {
                message: show.then(build),
                dismissed,
                addition,
            });
    }
}

fn start(window: &mut Window, cx: &mut App, expanded: bool) -> Shown {
    let timer = window.spawn(cx, async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let held = cx.update(|window, cx| {
                let shown = layer::get(window, cx).and_then(|l| l.results.shown.as_ref());
                if shown.is_some_and(|s| s.hovered || s.focus.contains_focused(window, cx)) {
                    return true;
                }
                hide(window, cx);
                false
            });
            if !matches!(held, Ok(true)) {
                break;
            }
        }
    });
    Shown {
        focus: cx.focus_handle(),
        _timer: timer,
        hovered: false,
        expanded,
    }
}

/// Render after the editors have contributed their lines, before a dialog covers the page.
#[derive(IntoElement)]
pub(crate) struct Overlay {
    pub(crate) width: gpui::Pixels,
    pub(crate) screen: bool,
}

impl RenderOnce for Overlay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let results = &mut layer::of(window, cx).results;
        let mut lines = results.lines.take();
        let available = lines.keys().copied().max();
        let width = results
            .beside
            .map_or(self.width, |room| room.min(self.width));
        if results.available.is_some() != available.is_some() {
            super::refresh_next_frame(window);
        }
        let hovered = results.shown.as_ref().is_some_and(|shown| shown.hovered);
        if results.available != available {
            results.shown = None;
            results.available = available;
        }
        let Some(id) = available else {
            return div().absolute().size_0().into_any_element();
        };
        let latest = !lines[&id].dismissed;
        if id > results.newest {
            results.newest = id;
            let mut shown = start(window, cx, false);
            shown.hovered = hovered;
            layer::of(window, cx).results.shown = Some(shown);
        }
        let results = &mut layer::of(window, cx).results;
        if !latest && results.shown.as_ref().is_some_and(|s| !s.expanded) {
            results.shown = None;
        }
        let Some(shown) = results.shown.as_ref() else {
            return div().absolute().size_0().into_any_element();
        };
        let message = latest.then(|| lines.remove(&id).unwrap().message.unwrap());
        let count = lines.len();
        let additions = lines.values().all(|line| line.addition);
        let open = count > 0 && shown.expanded;
        let earlier = (count > 0).then(|| {
            let words = match count {
                _ if additions => format!("Earlier additions ({count})"),
                1 => "1 older result".to_owned(),
                _ => format!("{count} older results"),
            };
            Button::quiet("older-results", format!("{count} older"))
                .name(words.clone())
                .hint(words)
                .expanded(open)
                .density(Density::Read)
                .on_click(move |_, window, cx| {
                    let results = &mut layer::of(window, cx).results;
                    if open && !latest {
                        results.shown = None;
                    } else if let Some(shown) = &mut results.shown {
                        shown.expanded = !open;
                    }
                    window.refresh();
                })
        });
        let row = div().id("current-result").w_full().min_w_0();
        let row = match message {
            Some(line) => row.child(line.current(earlier)),
            None => row.children(earlier),
        };
        let mut body = super::v_flex().gap(S).py(S).pl(XS).child(row);
        if open {
            let mut older: Vec<_> = lines.into_iter().collect();
            older.sort_unstable_by_key(|(order, _)| std::cmp::Reverse(*order));
            body = body.children(
                older
                    .into_iter()
                    .map(|(_, line)| line.message.unwrap().earlier().small()),
            );
        }
        let bar = super::menu::floating_bar()
            .relative()
            .occlude()
            .w_full()
            .max_w(NOTE_MEASURE)
            .flex()
            .flex_col()
            .max_h((Density::Read.row() + S) * 4. + S * 2.)
            .px(M)
            .id("window-results")
            .track_focus(&shown.focus)
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_hover(|hovered, window, cx| {
                if let Some(shown) = layer::of(window, cx).results.shown.as_mut() {
                    shown.hovered = *hovered;
                }
            })
            .child(
                super::scroll_column("window-results-scroll", body)
                    .fit()
                    .results(),
            );
        // The screen can have a second row for pan keys or Arrange. Keep the
        // bottom controls and the scroll lane free even when the older rows unfold.
        let rows = if self.screen { 2.0 } else { 1.0 };
        super::v_flex()
            .absolute()
            .bottom(Density::Read.row() * rows + S * 3.0 + SCROLL_BAR_WIDTH)
            .left(M)
            .w(width)
            .items_start()
            .child(super::named_target(
                bar,
                gpui::Role::Group,
                "Window results",
            ))
            .into_any_element()
    }
}
