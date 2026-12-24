//! Completed actions share the foot of the window. A page still owns its refusals and questions.
use super::{Button, Message, NavItem, layer, motion};
use crate::Page;
use crate::design::ResultOrder;
use crate::gui::SplatRoot;
use crate::gui::theme::{Density, M, MIN_TARGET, NOTE_MEASURE, S, SCROLL_BAR_WIDTH, XS};
use gpui::{
    AnyElement, App, AvailableSpace::MaxContent, Bounds, Context, Div, ElementId, FocusHandle,
    IntoElement, Pixels, Point, RenderOnce, ScrollHandle, Size, Stateful, Task, Window, div, point,
    prelude::*, px, size,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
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
    newest: ResultOrder,
    shown: Option<Shown>,
    available: Option<ResultOrder>,
    /// The DM pressed an Undo while the bar was there: the next older result comes in its place.
    undone: bool,
    /// An Undo gave its reason in a pane in this frame.
    refused: bool,
    /// What the bar stays off in this frame.
    clear: Vec<Bounds<Pixels>>,
    /// Where a pane shows its messages in this frame.
    messages: Vec<Bounds<Pixels>>,
    place: Option<Place>,
    /// Where the pointer pressed a menu row. The row went with its menu.
    menu_press: Option<Point<Pixels>>,
}

struct Shown {
    focus: FocusHandle,
    _timer: Task<()>,
    hovered: bool,
    expanded: bool,
    /// The older results are open to read.
    open: bool,
    caret: Option<Range<usize>>,
}

/// Where the bar stands. The next one starts there, on the same page in a window of this height.
struct Place {
    page: Page,
    foot: Pixels,
    bar: Bounds<Pixels>,
    came: Option<Came>,
    /// The newest result then.
    newest: ResultOrder,
}

/// Where the pointer was when the bar came, and whether the DM pressed a control there.
#[derive(Clone, Copy)]
struct Came {
    at: Point<Pixels>,
    pressed: bool,
}

pub(crate) fn begin(window: &Window, cx: &mut Context<SplatRoot>) {
    let owner = cx.entity_id();
    let layers = layer::of(window, cx);
    layers.root = Some(owner);
    layers.results.lines.get_mut().clear();
    layers.results.local.take();
    layers.results.beside = None;
    layers.results.clear.clear();
    layers.results.messages.clear();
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

/// How much of the end of `column` the bar stands over, once the frame is laid out.
pub(super) fn over(column: Bounds<Pixels>, window: &Window, cx: &App) -> Pixels {
    let place = layer::get(window, cx).and_then(|layers| layers.results.place.as_ref());
    let place = place.filter(|place| place.bar.intersects(&column));
    place.map_or(px(0.), |place| column.bottom() - place.bar.top())
}

/// A column, how far it is scrolled and the most that it scrolls.
type Scrolled = (Bounds<Pixels>, Pixels, Pixels);

pub(super) fn scrolled(handle: &ScrollHandle) -> Scrolled {
    let (from, most) = (-handle.offset().y, handle.max_offset().y);
    (handle.bounds(), from, most)
}

/// A list that draws only its rows in view, with [`room`] after them.
#[derive(IntoElement)]
pub(super) struct Roomy<S, L>
where
    S: Fn() -> Scrolled + 'static,
    L: FnOnce(Pixels) -> AnyElement + 'static,
{
    pub(super) id: ElementId,
    pub(super) scrolled: S,
    /// Holds the room for the scroll bar.
    pub(super) empty: Rc<Cell<Pixels>>,
    pub(super) list: L,
}

impl<S, L> RenderOnce for Roomy<S, L>
where
    S: Fn() -> Scrolled + 'static,
    L: FnOnce(Pixels) -> AnyElement + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room(&self.id, (self.scrolled)(), window, cx);
        self.empty.set(room);
        (self.list)(room)
    }
}

/// The room to add under the last row of a column, so that the row can go clear of the bar. After
/// the bar it stays as far as the DM scrolled into it: then nothing moves. A column that has only
/// this room in view draws no rows, so one row's height is left.
pub(super) fn room(
    id: &ElementId,
    (column, from, most): Scrolled,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let key = (id.clone(), "result-room");
    let kept = window.use_keyed_state(key, cx, |_, _| Rc::new(Cell::new(px(0.))));
    let kept = kept.read(cx).clone();
    let bar = over(column, window, cx);
    #[cfg(test)]
    if bar > px(0.) {
        super::probe::layout::roomy(column);
    }
    let into = match from > px(0.) {
        true => (from + kept.get() - most).min(kept.get()),
        false => px(0.),
    };
    let room = into.max(if bar > px(0.) { bar + S } else { px(0.) });
    let most = column.size.height - Density::Read.row();
    kept.set(room.min(most).max(px(0.)));
    kept.get()
}

/// Put this on the thing that a result is about, such as a new tile, and on the row of controls at
/// the foot of a page. The bar goes above it, if the page has the room there.
pub(crate) fn keep_clear() -> impl IntoElement {
    super::on_prepaint(|thing, window, cx| {
        let seen = thing.intersect(&window.content_mask().bounds);
        layer::of(window, cx).results.clear.push(seen);
    })
}

/// Put this on the messages at the foot of a pane. A bar that comes goes above them. When a new
/// message comes under a bar that stands, the bar closes, or goes above the reason of its Undo.
pub(crate) fn keep_messages_clear() -> impl IntoElement {
    super::on_prepaint(|messages, window, cx| {
        let seen = messages.intersect(&window.content_mask().bounds);
        let results = &mut layer::of(window, cx).results;
        results.clear.push(seen);
        results.messages.push(seen);
    })
}

/// The bar stays off the control that a key reached. A tile or a page is no such control.
pub(super) fn keep_clear_of_keyboard(due: bool) -> impl IntoElement {
    super::on_prepaint(move |control, window, cx| {
        let results = &mut layer::of(window, cx).results;
        let small = control.size.height <= Density::Read.row() * 2.;
        let covers = |place: &Place| place.bar.intersects(&control);
        if small && !due {
            results.clear.push(control);
        } else if small && results.place.as_ref().is_some_and(covers) {
            // Its column scrolls it clear first, if it can.
            super::refresh_next_frame(window);
        }
    })
}

/// The DM sees the words that they write: a move of the caret under the bar closes the bar.
pub(super) fn caret_at(at: Bounds<Pixels>, selected: Range<usize>, window: &Window, cx: &mut App) {
    let results = &mut layer::of(window, cx).results;
    let place = results.place.as_ref().map(|place| place.bar);
    let Some((line, bar)) = results.shown.as_mut().zip(place) else {
        return;
    };
    let last = line.caret.replace(selected);
    if last.is_some_and(|last| Some(last) != line.caret) && bar.intersects(&at) {
        results.shown = None;
        super::refresh_next_frame(window);
    }
}

/// An Undo in the bar takes one result away, and the next older one can have an Undo too. Or it
/// gives its reason in the pane, and the bar goes above that. An Undo on the page does neither.
pub(super) fn undone(window: &Window, cx: &mut App) {
    let at = window.mouse_position();
    let results = &layer::of(window, cx).results;
    let focus = results.shown.as_ref().map(|shown| shown.focus.clone());
    let bar = results.place.as_ref().map(|place| place.bar);
    let inside = match window.last_input_was_keyboard() {
        true => focus.is_some_and(|focus| focus.contains_focused(window, cx)),
        false => focus.is_some() && bar.is_some_and(|bar| bar.contains(&at)),
    };
    let results = &mut layer::of(window, cx).results;
    if let Some(place) = results.place.as_mut().filter(|_| inside) {
        results.undone = true;
        place.came = Some(Came { at, pressed: false });
    }
}

/// The bar, unless the keyboard is in it.
#[cfg(test)]
pub(crate) fn beside_keyboard(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let results = &layer::get(window, cx)?.results;
    let inside = |shown: &Shown| shown.focus.contains_focused(window, cx);
    let place = results.place.as_ref()?;
    (!results.shown.as_ref().is_some_and(inside)).then_some(place.bar)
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
        let show = self.undone
            || order > self.newest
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
                let used = |s: &Shown| s.hovered || s.open || s.focus.contains_focused(window, cx);
                if shown.is_some_and(used) {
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
        open: false,
        caret: None,
    }
}

/// The place of the bar. It stays where the last one stood, else it goes to its usual place at
/// the foot, and above each thing in `clear` with room for it there.
fn place(
    bar: Size<Pixels>,
    area: Bounds<Pixels>,
    clear: &[Bounds<Pixels>],
    last: Option<Pixels>,
) -> Bounds<Pixels> {
    let at = |bottom| Bounds::new(point(area.left() + M, bottom - bar.height), bar);
    let fits = |bar: &Bounds<Pixels>| bar.top() >= area.top();
    let usual = area.bottom() - Density::Read.row() - S * 3. - SCROLL_BAR_WIDTH;
    // The bar with the gap under it. One pixel less, so a bar just above a thing is clear of it.
    let meets = |thing: &Bounds<Pixels>, bar: &Bounds<Pixels>| {
        let gap = size(bar.size.width, bar.size.height + S - px(1.));
        thing.intersects(&Bounds::new(bar.origin, gap))
    };
    let stays = |bar: &Bounds<Pixels>| {
        bar.bottom() <= usual && fits(bar) && !clear.iter().any(|thing| meets(thing, bar))
    };
    if let Some(bar) = last.map(at).filter(stays) {
        return bar;
    }
    let mut bar = at(usual);
    loop {
        let under = clear.iter().filter(|thing| meets(thing, &bar));
        match under.map(|thing| at(thing.top() - S)).find(fits) {
            Some(above) => bar = above,
            None => return bar,
        }
    }
}

/// Render after the editors have contributed their lines, before a dialog covers the page.
#[derive(IntoElement)]
pub(crate) struct Overlay {
    pub(crate) width: Pixels,
    pub(crate) page: Page,
    /// What Ctrl+Z said. It stands above a result.
    pub(crate) notice: Option<String>,
}

impl RenderOnce for Overlay {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let page = self.page;
        let beside = layer::of(window, cx).results.beside;
        let most = beside.map_or(self.width, |room| room.min(self.width));
        let most = most.min(NOTE_MEASURE);
        let notice = self.notice.take();
        let notice = notice.map(|words| Message::new(super::Tone::Info, words).small());
        let bar = bar(notice, window, cx);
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
        if bar.is_none() {
            layer::of(window, cx).results.place = None;
        }
        let bar = bar.map(|bar| {
            let bar = bar
                .w_full()
                .when(away > 0.0, |bar| bar.opacity(1.0 - 0.75 * away));
            super::named_target(bar, gpui::Role::Group, "Window results").into_any_element()
        });
        // The page is laid out before this, so the bar has its place in its first frame.
        let settle = move |area, window: &mut Window, cx: &mut App| {
            let mut bar = bar?;
            let place = settle(&mut bar, page, most, area, window, cx)?;
            bar.prepaint_at(place + point(px(0.), S * away), window, cx);
            Some(bar)
        };
        super::covering_canvas(gpui::canvas(settle, |_, bar, window, cx| {
            if let Some(mut bar) = bar {
                bar.paint(window, cx);
            }
        }))
    }
}

fn settle(
    bar: &mut AnyElement,
    page: Page,
    most: Pixels,
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Point<Pixels>> {
    let natural = bar.layout_as_root(size(MaxContent, MaxContent), window, cx);
    let by_key = window.last_input_was_keyboard();
    let pointer = window.mouse_position();
    let results = &mut layer::of(window, cx).results;
    let mut last = results
        .place
        .take()
        .filter(|last| last.page == page && last.foot == area.bottom());
    if let Some(stands) = last.as_mut().filter(|last| last.came.is_some()) {
        let mut messages = results.messages.iter();
        let covers = messages.any(|messages| messages.intersects(&stands.bar));
        if results.refused || covers && results.undone {
            results.undone = false;
            stands.came = Some(Came {
                at: pointer,
                pressed: false,
            });
        } else if covers && results.newest > stands.newest {
            // A result that came with the message shows above it.
            stands.came = None;
        } else if covers && results.shown.is_some() {
            results.shown = None;
            super::refresh_next_frame(window);
            return None;
        }
    }
    let mut clear = std::mem::take(&mut results.clear);
    let open = results.shown.as_ref().is_some_and(|shown| shown.open);
    let from_menu = results.menu_press.take() == Some(pointer);
    let came = last.as_ref().and_then(|last| last.came);
    let moved = came.is_some_and(|came| !by_key && came.at != pointer);
    let came = came.unwrap_or(Came {
        at: pointer,
        pressed: !by_key && !from_menu,
    });
    if moved {
        // The pointer can be on the bar or on its way to it.
        clear = std::mem::take(&mut results.messages);
    } else if came.pressed {
        clear.push(Bounds::centered_at(came.at, size(px(0.), px(0.))).dilate(MIN_TARGET));
    }
    let last = last.map(|last| last.bar);
    // The bar does not get smaller under the pointer.
    let wide = last.map_or(natural.width, |last| last.size.width.max(natural.width));
    let wide = if open { most } else { wide.ceil().min(most) };
    let bar = bar.layout_as_root(size(wide.into(), MaxContent), window, cx);
    let place = place(bar, area, &clear, last.map(|last| last.bottom()));
    if last != Some(place) {
        // What the bar covers was laid out before it.
        super::refresh_next_frame(window);
    }
    let results = &mut layer::of(window, cx).results;
    results.place = Some(Place {
        page,
        foot: area.bottom(),
        bar: place,
        came: Some(came),
        newest: results.newest,
    });
    Some(place.origin)
}

/// What Ctrl+Z said, over the results.
fn bar(notice: Option<Message>, window: &mut Window, cx: &mut App) -> Option<Stateful<Div>> {
    let Some((lines, open, focus)) = lines(window, cx) else {
        let bar = super::menu::floating_bar().occlude().id("window-notice");
        return notice.map(|notice| bar.p(S).child(notice));
    };
    let body = super::v_flex().gap(S).pt(XS).pl(XS);
    let notice = notice.map(|notice| div().pt(XS).child(notice));
    let body = body.children(notice).child(lines);
    let bar = keeps_keyboard(super::menu::floating_bar())
        // A press beside its controls closes it, and reaches nothing that it hides.
        .on_any_mouse_down(|_, window, cx| {
            if !window.default_prevented() {
                hide(window, cx);
            }
        })
        .occlude()
        .flex()
        .flex_col()
        // Four rows. More rows scroll.
        .when(open, |bar| {
            bar.max_h((Density::Read.row() + S) * 4. + S * 2.)
        })
        .px(M)
        .id("window-results")
        .track_focus(&focus)
        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
        .on_hover(|hovered, window, cx| {
            if let Some(shown) = layer::of(window, cx).results.shown.as_mut() {
                shown.hovered = *hovered;
            }
        })
        .child(
            super::scroll_column("window-results-scroll", body)
                .foot(XS)
                .fit()
                .results(),
        );
    Some(bar)
}

/// The newest result and the older ones, while they show, and whether the older ones are open.
fn lines(window: &mut Window, cx: &mut App) -> Option<(Div, bool, FocusHandle)> {
    let results = &mut layer::of(window, cx).results;
    let mut lines = results.lines.take();
    let asks = results.local.get() > results.told;
    results.told = results.told.max(results.local.get());
    let available = lines.keys().copied().max();
    // The answer of an Undo can come later. A refused one leaves the results as they are.
    let changed = results.available != available;
    let refused = asks && results.undone && !changed;
    results.refused = refused;
    let undone = !asks && results.undone && changed;
    results.undone &= !asks && !undone && results.shown.is_some();
    if results.available.is_some() != available.is_some() {
        super::refresh_next_frame(window);
    }
    let last = results.shown.as_ref();
    let (hovered, open) = last.map_or((false, false), |last| (last.hovered, last.open));
    let stood = last.is_some();
    if changed {
        results.shown = None;
        results.available = available;
    }
    let id = available?;
    let latest = !lines[&id].dismissed;
    let next = undone && stood && results.shown.is_none();
    if id > results.newest || next {
        results.newest = results.newest.max(id);
        // Under the pointer the bar keeps its place for the next result.
        if let Some(place) = results.place.as_mut().filter(|_| !hovered) {
            place.came = None;
        }
        let mut shown = start(window, cx, next && open);
        shown.hovered = hovered;
        layer::of(window, cx).results.shown = Some(shown);
    } else if asks && !refused {
        results.shown = None;
    }
    let results = &mut layer::of(window, cx).results;
    if !latest && results.shown.as_ref().is_some_and(|s| !s.expanded) {
        results.shown = None;
    }
    let shown = results.shown.as_mut()?;
    let message = latest.then(|| lines.remove(&id).unwrap().message.unwrap());
    let count = lines.len();
    let additions = lines.values().all(|line| line.addition);
    let open = count > 0 && shown.expanded;
    shown.open = open;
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
    let mut body = super::v_flex().gap(S).child(row);
    if open {
        let mut older: Vec<_> = lines.into_iter().collect();
        older.sort_unstable_by_key(|(order, _)| std::cmp::Reverse(*order));
        body = body.children(
            older
                .into_iter()
                .map(|(_, line)| line.message.unwrap().earlier().small()),
        );
    }
    Some((body, open, shown.focus.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_keeps_its_gap_above_a_thing_that_it_does_not_cover() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(900.), px(600.)));
        let bar = size(px(300.), px(36.));
        let usual = place(bar, area, &[], None);
        let near = |gap| Bounds::new(point(px(0.), usual.bottom() + gap), size(px(900.), px(40.)));
        for last in [None, Some(usual.bottom())] {
            let (close, clear) = (near(px(3.)), near(S));
            assert_eq!(place(bar, area, &[close], last).bottom(), close.top() - S);
            assert_eq!(place(bar, area, &[clear], last), usual);
        }
    }
}
