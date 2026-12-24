//! Completed actions share the foot of the window. A page still owns its refusals and questions.
use super::{Button, Message, NavItem, layer, motion};
use crate::design::ResultOrder;
use crate::gui::SplatRoot;
use crate::gui::theme::{Density, M, MIN_TARGET, NOTE_MEASURE, S, SCROLL_BAR_WIDTH, XS};
use gpui::{
    App, Bounds, Context, Div, FocusHandle, IntoElement, Pixels, Point, RenderOnce, Task, Window,
    div, point, prelude::*, px,
};
use std::cell::{Cell, RefCell};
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
    /// The newest refusal or question that a pane shows in this frame.
    local: Cell<ResultOrder>,
    /// The newest one that a pane has shown.
    told: ResultOrder,
    beside: Option<Pixels>,
    // The page and its side panel, as the last frame drew them.
    area: Bounds<Pixels>,
    newest: ResultOrder,
    shown: Option<Shown>,
    available: Option<ResultOrder>,
    /// Where the pointer pressed a menu row. The row went with its menu.
    menu_press: Option<Point<Pixels>>,
}

struct Shown {
    focus: FocusHandle,
    _timer: Task<()>,
    hovered: bool,
    /// Where the pointer was when the bar had its place. Nobody aims at a bar before that.
    pointer: Option<Point<Pixels>>,
    expanded: bool,
    // How far the bar stands above its usual place. Set when it first shows.
    lift: Option<Pixels>,
    place: Bounds<Pixels>,
    // How far below its place the bar is drawn while it comes.
    below: Pixels,
    /// The caret that the line covers.
    caret: Option<Bounds<Pixels>>,
}

pub(crate) fn begin(window: &Window, cx: &mut Context<SplatRoot>) {
    let owner = cx.entity_id();
    let layers = layer::of(window, cx);
    layers.root = Some(owner);
    layers.results.lines.get_mut().clear();
    layers.results.local.take();
    layers.results.beside = None;
}

/// The spare column to the left of an editor, measured from the page's text edge.
pub(crate) fn beside_editor(width: Pixels, window: &Window, cx: &mut App) {
    if width > px(0.) {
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

/// A row of a menu acts, and the menu closes: the bar has nothing there to stay clear of.
pub(super) fn menu_pressed(window: &Window, cx: &mut App) {
    layer::of(window, cx).results.menu_press = Some(window.mouse_position());
}

/// How much of the end of `column` the line stands over, once the frame is laid out.
pub(super) fn over(column: Bounds<Pixels>, window: &Window, cx: &App) -> Pixels {
    let shown = layer::get(window, cx).and_then(|layers| layers.results.shown.as_ref());
    let line = shown.filter(|line| line.place.intersects(&column));
    line.map_or(px(0.), |line| column.bottom() - line.place.top())
}

/// Put this on the thing that a result is about, such as a new tile, and on the messages at the foot
/// of a page. The bar goes above it, if the page has the room there.
pub(crate) fn keep_clear() -> impl IntoElement {
    super::on_prepaint(|thing, window, cx| {
        let by_key = window.last_input_was_keyboard();
        let results = &mut layer::of(window, cx).results;
        let (area, shown) = (results.area, results.shown.as_mut());
        // The pointer can be on the bar or on its way to it, so the bar moves only while the
        // pointer rests where it was when the bar had its place.
        let at = window.mouse_position();
        let held =
            |bar: &Shown| !by_key && (bar.hovered || bar.pointer.is_some_and(|from| from != at));
        let Some(shown) = shown.filter(|bar| !held(bar) && bar.place.intersects(&thing)) else {
            return;
        };
        let up = shown.place.bottom() - thing.top() + S;
        if shown.place.top() - up >= area.top() {
            shown.lift = Some(shown.lift.unwrap_or_default() + up);
            shown.place.origin.y -= up;
            super::refresh_next_frame(window);
        }
    })
}

/// The DM sees the words that they write: a move of a caret under the line closes the line. A
/// scroll moves the caret only up or down.
pub(super) fn caret_at(at: Bounds<Pixels>, window: &Window, cx: &mut App) {
    let shown = &mut layer::of(window, cx).results.shown;
    let Some(line) = shown.as_mut().filter(|line| line.place.intersects(&at)) else {
        return;
    };
    if (line.caret.replace(at)).is_some_and(|last| last.left() != at.left()) {
        *shown = None;
        super::refresh_next_frame(window);
    }
}

/// The bar, unless the keyboard is in it.
#[cfg(test)]
pub(crate) fn beside_keyboard(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let shown = layer::get(window, cx)?.results.shown.as_ref()?;
    (!shown.focus.contains_focused(window, cx)).then_some(shown.place)
}

/// A press of the pointer leaves the keyboard where the DM writes: the control can go away with
/// its result, and the next words with it. The control still shows the press, so the default ends
/// only at the control ([`super::focus::tab_stop_due`]) or here.
fn keeps_keyboard<E: InteractiveElement>(element: E) -> E {
    element
        .capture_any_mouse_down(|_, window, cx| {
            layer::of(window, cx).focus.stays = true;
            window.defer(cx, |window, cx| layer::of(window, cx).focus.stays = false);
        })
        .on_any_mouse_down(|_, window, _| window.prevent_default())
}

/// An action such as removing a pasted picture has no keyboard equivalent. The DM can
/// ask to see the actions that still apply to the open objects, even after the timer.
pub(crate) fn history(window: &Window, cx: &App) -> Option<Div> {
    let results = &layer::get(window, cx)?.results;
    results.available.map(|_| {
        let item = NavItem::new(
            "show-results",
            crate::gui::icons::TRACKER_HISTORY,
            "Recent actions",
        )
        .hint("Show recent actions for the items in view")
        .on_click(|_, window, cx| {
            let shown = start(window, cx, true);
            layer::of(window, cx).results.shown = Some(shown);
            window.refresh();
        });
        keeps_keyboard(div()).child(item)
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

/// A pane shows a refusal or a question at its foot, where the results lie.
pub(crate) fn in_pane(cx: &Context<SplatRoot>, order: ResultOrder) {
    let local = &layer::for_root(cx).results.local;
    local.set(local.get().max(order));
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
        pointer: None,
        expanded,
        lift: None,
        place: Bounds::default(),
        below: px(0.),
        caret: None,
    }
}

/// The bar with four rows open. More rows scroll.
fn tallest() -> Pixels {
    (Density::Read.row() + S) * 4. + S * 2.
}

/// The room to add below the bar, so that it never comes over the control that the DM just pressed.
fn lift(
    area: Bounds<Pixels>,
    foot: Pixels,
    width: Pixels,
    pointer: Option<Point<Pixels>>,
) -> Pixels {
    let (left, bottom) = (area.left() + M, area.bottom() - foot);
    let bar = Bounds::from_corners(
        point(left, bottom - tallest()),
        point(left + width.min(NOTE_MEASURE), bottom),
    );
    pointer
        .filter(|pointer| bar.dilate(MIN_TARGET).contains(pointer))
        .map_or(px(0.), |pointer| {
            (bottom - pointer.y + MIN_TARGET).max(px(0.))
        })
}

/// Render after the editors have contributed their lines, before a dialog covers the page.
#[derive(IntoElement)]
pub(crate) struct Overlay {
    pub(crate) width: Pixels,
    pub(crate) screen: bool,
}

impl RenderOnce for Overlay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let area = super::on_prepaint(|bounds, window, cx| {
            layer::of(window, cx).results.area = bounds;
        });
        let bar = self.bar(window, cx);
        // A message in the place of another one stands at once, and each one goes at once.
        let away = motion::follow(
            "window-results-motion",
            &bar.is_some(),
            0.0,
            motion::Length::Panel,
            |was, _| f32::from(u8::from(!was)),
            window,
            cx,
        );
        if let Some(shown) = &mut layer::of(window, cx).results.shown {
            shown.below = S * away;
        }
        let bar = bar.map(|bar| {
            bar.when(away > 0.0, |bar| {
                bar.mb(-S * away).opacity(1.0 - 0.75 * away)
            })
        });
        div().absolute().inset_0().child(area).children(bar)
    }
}

impl Overlay {
    fn bar(self, window: &mut Window, cx: &mut App) -> Option<Div> {
        let results = &mut layer::of(window, cx).results;
        let mut lines = results.lines.take();
        let asks = results.local.get() > results.told;
        results.told = results.told.max(results.local.get());
        let available = lines.keys().copied().max();
        let width = results
            .beside
            .map_or(self.width, |room| room.min(self.width));
        if results.available.is_some() != available.is_some() {
            super::refresh_next_frame(window);
        }
        // Under the pointer the bar keeps its place for the next result.
        let held = results.shown.as_ref().filter(|shown| shown.hovered);
        let held = held.map(|shown| shown.lift);
        if results.available != available {
            results.shown = None;
            results.available = available;
        }
        let id = available?;
        let latest = !lines[&id].dismissed;
        if id > results.newest {
            results.newest = id;
            let mut shown = start(window, cx, false);
            shown.hovered = held.is_some();
            shown.lift = held.flatten();
            layer::of(window, cx).results.shown = Some(shown);
        } else if asks {
            results.shown = None;
        }
        let results = &mut layer::of(window, cx).results;
        if !latest && results.shown.as_ref().is_some_and(|s| !s.expanded) {
            results.shown = None;
        }
        let area = results.area;
        let menu_press = &mut results.menu_press;
        let shown = results.shown.as_mut()?;
        // The screen can have a second row for pan keys or Arrange. Keep the
        // bottom controls and the scroll lane free even when the older rows unfold.
        let rows = if self.screen { 2.0 } else { 1.0 };
        let foot = Density::Read.row() * rows + S * 3.0 + SCROLL_BAR_WIDTH;
        // An action by key leaves the bar in its usual place, wherever the pointer rests.
        let pointer = (!window.last_input_was_keyboard()).then(|| window.mouse_position());
        let lift = *shown.lift.get_or_insert_with(|| {
            let pressed = menu_press.take();
            let pointer = pointer.filter(|at| pressed != Some(*at));
            lift(area, foot, width, pointer)
        });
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
        let bar = keeps_keyboard(super::menu::floating_bar())
            .relative()
            .occlude()
            .w_full()
            .max_w(NOTE_MEASURE)
            .flex()
            .flex_col()
            .max_h(tallest())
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
            )
            .child(super::on_prepaint(move |place, window, cx| {
                let pointer = window.mouse_position();
                if let Some(shown) = &mut layer::of(window, cx).results.shown {
                    // What the bar can cover was laid out before it. The next frame moves the bar.
                    if shown.place.is_empty() {
                        super::refresh_next_frame(window);
                    } else {
                        shown.pointer.get_or_insert(pointer);
                    }
                    // Where the next frame draws it: this one can have moved it.
                    let up = shown.lift.unwrap_or(lift) - lift;
                    shown.place = place - point(px(0.), shown.below + up);
                }
            }));
        let bar = super::v_flex()
            .absolute()
            .bottom(foot + lift)
            .left(M)
            .w(width)
            .items_start()
            .child(super::named_target(
                bar,
                gpui::Role::Group,
                "Window results",
            ));
        Some(bar)
    }
}
