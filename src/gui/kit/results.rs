//! Completed actions share the foot of the window. A page still owns its refusals and questions.
use super::{Button, Message, layer};
use crate::design::ResultOrder;
use crate::gui::SplatRoot;
use crate::gui::theme::{Density, L, NOTE_MEASURE, S, SCROLL_BAR_WIDTH, XS};
use gpui::{App, Context, FocusHandle, IntoElement, RenderOnce, Task, Window, div, prelude::*};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

struct Line {
    message: Message,
    dismissed: bool,
    addition: bool,
}

#[derive(Default)]
pub(super) struct Results {
    // Built anew by the visible pages and editors. The stores own every action and its checks.
    lines: RefCell<BTreeMap<ResultOrder, Line>>,
    newest: ResultOrder,
    shown: Option<Shown>,
    expanded: bool,
    available: bool,
}

struct Shown {
    focus: FocusHandle,
    _timer: Task<()>,
    hovered: bool,
}

pub(crate) fn begin(window: &Window, cx: &mut Context<SplatRoot>) {
    let owner = cx.entity_id();
    let layers = layer::of(window, cx);
    layers.root = Some(owner);
    layers.results.lines.get_mut().clear();
}

/// Done closes the result of the layout change, leaving its step with the screen.
pub(crate) fn end(order: ResultOrder, window: &Window, cx: &mut App) {
    let results = &mut layer::of(window, cx).results;
    if results.newest == order {
        results.shown = None;
        results.expanded = false;
    }
}

/// An action such as removing a pasted picture has no keyboard equivalent. The DM can
/// ask to see the actions that still apply to the open objects, even after the timer.
pub(crate) fn history(window: &Window, cx: &App) -> Option<Button> {
    let results = &layer::get(window, cx)?.results;
    results.available.then(|| {
        Button::quiet("show-results", "Recent actions")
            .density(Density::Read)
            .on_click(|_, window, cx| {
                let shown = start(window, cx);
                let results = &mut layer::of(window, cx).results;
                results.expanded = true;
                results.shown = Some(shown);
                window.refresh();
            })
    })
}

pub(crate) fn report(
    cx: &Context<SplatRoot>,
    order: ResultOrder,
    message: Message,
    dismissed: bool,
) {
    let results = &layer::for_root(cx).results;
    results.lines.borrow_mut().insert(
        order,
        Line {
            message,
            dismissed,
            addition: false,
        },
    );
}

pub(super) fn addition(window: &Window, cx: &App, order: ResultOrder, message: Message) {
    if let Some(layers) = layer::get(window, cx) {
        layers.results.lines.borrow_mut().insert(
            order,
            Line {
                message,
                dismissed: false,
                addition: true,
            },
        );
    }
}

fn start(window: &mut Window, cx: &mut App) -> Shown {
    let timer = window.spawn(cx, async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let held = cx.update(|window, cx| {
                let shown = layer::get(window, cx).and_then(|l| l.results.shown.as_ref());
                if shown.is_some_and(|s| s.hovered || s.focus.contains_focused(window, cx)) {
                    return true;
                }
                let results = &mut layer::of(window, cx).results;
                results.shown = None;
                results.expanded = false;
                window.refresh();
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
    }
}

/// Render after the editors have contributed their lines, before a dialog covers the page.
#[derive(IntoElement)]
pub(crate) struct Overlay;

impl RenderOnce for Overlay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let results = &mut layer::of(window, cx).results;
        let mut lines = results.lines.take();
        if results.available == lines.is_empty() {
            results.available = !lines.is_empty();
            super::refresh_next_frame(window);
        }
        let Some((&id, _)) = lines.last_key_value() else {
            results.shown = None;
            results.expanded = false;
            return div().absolute().size_0().into_any_element();
        };
        if id > results.newest {
            results.newest = id;
            results.expanded = false;
            let shown = start(window, cx);
            layer::of(window, cx).results.shown = Some(shown);
        }
        let results = &mut layer::of(window, cx).results;
        if id < results.newest && !results.expanded {
            results.shown = None;
        }
        let Some(shown) = results.shown.as_ref() else {
            return div().absolute().size_0().into_any_element();
        };
        let latest = id == results.newest && !lines[&id].dismissed;
        let message = latest.then(|| lines.pop_last().unwrap().1.message);
        let count = lines.len();
        let additions = lines.values().all(|line| line.addition);
        let open = count > 0 && results.expanded;
        let earlier = (count > 0).then(|| {
            let words = match count {
                _ if additions => format!("Earlier additions ({count})"),
                1 => "1 older result".to_owned(),
                _ => format!("{count} older results"),
            };
            Button::quiet("older-results", words)
                .expanded(open)
                .density(Density::Read)
                .on_click(move |_, window, cx| {
                    let results = &mut layer::of(window, cx).results;
                    results.expanded = !open;
                    if open && !latest {
                        results.shown = None;
                    }
                    window.refresh();
                })
        });
        let row = super::h_flex()
            .gap(S)
            .children(message.map(|line| div().flex_1().min_w_0().child(line.small())))
            .children(earlier);
        let mut body = super::v_flex().gap(S).py(S).child(row);
        if open {
            body = body.children(
                lines
                    .into_values()
                    .rev()
                    .map(|line| line.message.earlier().small()),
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
            .px(L)
            .id("window-results")
            .track_focus(&shown.focus)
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
        super::v_flex()
            .absolute()
            .bottom(Density::Read.row() + L + S + SCROLL_BAR_WIDTH + XS)
            .left(L)
            .right(L)
            .items_start()
            .child(super::named_target(
                bar,
                gpui::Role::Group,
                "Window results",
            ))
            .into_any_element()
    }
}
