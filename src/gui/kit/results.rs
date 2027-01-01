//! The window shows one result for completed actions. A page still owns its refusals and questions.
use super::{Button, Message, NavItem, layer, motion};
use crate::design::ResultOrder;
#[cfg(test)]
use crate::gui::SplatRoot;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, M, MIN_TARGET, NOTE_MEASURE, S, SCROLL_BAR_WIDTH, XS,
};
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
    /// Undo buttons in view in this window, including those in Recent actions.
    undo_buttons: Vec<ResultOrder>,
    /// Refusals and questions that panes show in this frame.
    local: RefCell<Vec<ResultOrder>>,
    /// The keyboard refusal to bring into view on this draw.
    reveal: Cell<Option<ResultOrder>>,
    /// The newest one that a pane has shown.
    told: ResultOrder,
    beside: Option<Pixels>,
    /// A blank header line, kept after layout only if the result fits.
    spare: Option<Bounds<Pixels>>,
    /// A better place for the foot of the bar, measured in the current layout.
    column: Option<Bounds<Pixels>>,
    /// Visible tiles and the top of their scrolling area.
    tiles: Vec<Bounds<Pixels>>,
    grid_top: Pixels,
    newest: ResultOrder,
    shown: Option<Shown>,
    available: Option<ResultOrder>,
    /// The DM pressed an Undo while the bar was there: the next older result comes in its place.
    undone: bool,
    /// An Undo gave its reason in a pane in this frame.
    refused: bool,
    /// What the bar stays off in this frame.
    clear: Vec<Bounds<Pixels>>,
    /// A row can ask for a reveal before the result has its final size.
    // Use the page discriminant. Two pages can have the same label.
    requested: Option<(usize, String)>,
    follow: Option<(usize, String)>,
    /// Where a pane shows its messages in this frame.
    messages: Vec<Bounds<Pixels>>,
    place: Option<Place>,
    /// Where the pointer pressed a thing over the page: a menu row, which goes with its menu, or the
    /// bar.
    over_page: Option<Point<Pixels>>,
    /// The DM turned the wheel after the last press or key.
    wheel: bool,
    /// How many results the last frame had, and whether this frame has fewer.
    count: usize,
    fewer: bool,
}

/// What the DM did last in the window.
pub(crate) enum Input {
    Key,
    Press(Point<Pixels>),
    Wheel,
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
    page: usize,
    foot: Pixels,
    bar: Bounds<Pixels>,
    in_header: bool,
    column: Option<Bounds<Pixels>>,
    page_width: Pixels,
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

pub(crate) fn begin<V: 'static>(window: &Window, cx: &mut Context<V>) {
    let owner = cx.entity_id();
    let layers = layer::of(window, cx);
    layers.root = Some(owner);
    layers.results.lines.get_mut().clear();
    layers.results.undo_buttons.clear();
    layers.results.local.get_mut().clear();
    layers.results.reveal.set(None);
    layers.results.beside = None;
    layers.results.spare = None;
    layers.results.column = None;
    layers.results.tiles.clear();
    layers.results.clear.clear();
    layers.results.messages.clear();
    let results = &mut layers.results;
    results.follow = results.requested.take().filter(|_| results.place.is_some());
}

/// Reveal the same row once more after the result and the column's extra room
/// have been measured. A later wheel turn or key never keeps following the row.
pub(crate) fn follow_row(
    page: usize,
    key: &str,
    requested: bool,
    window: &Window,
    cx: &mut App,
) -> bool {
    let results = &mut layer::of(window, cx).results;
    if requested {
        results.requested = Some((page, key.to_owned()));
    }
    requested
        || results
            .follow
            .as_ref()
            .is_some_and(|(owner, row)| *owner == page && row == key)
}

/// The spare column to the left of an editor, measured from the page's text edge.
pub(crate) fn beside_editor(width: Pixels, window: &Window, cx: &mut App) {
    if width > px(0.) {
        layer::of(window, cx).results.beside =
            Some(width - crate::gui::theme::L - SCROLL_BAR_WIDTH);
    }
}

/// A blank line in a fixed header. A short result can use the line and its padding.
pub(crate) fn spare_line() -> impl IntoElement {
    super::on_prepaint(|line, window, cx| {
        let visible = line.intersect(&window.content_mask().bounds);
        layer::of(window, cx).results.spare = Some(visible);
    })
}

/// Use the foot of this column instead of covering the list beside it.
pub(crate) fn prefer_column() -> impl IntoElement {
    super::on_prepaint(|column, window, cx| {
        layer::of(window, cx).results.column =
            Some(column.intersect(&window.content_mask().bounds));
    })
}

/// A short reader can leave space below its last line.
pub(crate) fn spare_below() -> impl IntoElement {
    super::on_prepaint(|body, window, cx| {
        let view = window.content_mask().bounds;
        // Even a full reader tells a result held under the pointer where its
        // right edge is. Undo can bring back a panel beside the reader.
        let results = &mut layer::of(window, cx).results;
        let top = (body.bottom() + S).min(view.bottom());
        let room = size(body.size.width, view.bottom() - top);
        results.column = Some(Bounds::new(point(body.left(), top), room));
        // The reader and the next result can grow on different frames.
        // Bring the end clear if it is nearby. Never follow a wheel turn
        // or jump to the foot of a note that runs well past the view.
        if let Some(last) = results.place.as_ref()
            && last.column.is_some()
            && !results.wheel
            && results.pressed_here(last, window)
            && top > last.bar.top()
            && body.bottom() <= view.bottom() + last.bar.size.height
        {
            let end = Bounds::new(point(body.left(), body.bottom()), size(body.size.width, S));
            super::reveal::ask(end, super::reveal::Align::Least, window, cx);
        }
    })
}

/// Leave space for the whole tile, including controls below its focused row.
/// A tracker in Lookup can have several more tasks waiting directly below it.
pub(crate) fn tile(beside: bool) -> impl IntoElement {
    super::on_prepaint(move |tile, window, cx| {
        let view = window.content_mask().bounds;
        let visible = tile.intersect(&view);
        if visible.is_empty() {
            return;
        }
        let results = &mut layer::of(window, cx).results;
        results.grid_top = view.top();
        results.tiles.push(visible);
        let left = visible.right() + S;
        if beside && view.right() > left {
            let room = size(view.right() - left - SCROLL_BAR_WIDTH, view.size.height);
            results.column = Some(Bounds::new(point(left, view.top()), room));
        }
    })
}

/// A change of editor can put away a result. The owner still has its Undo.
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

pub(crate) fn input(input: Input, window: &Window, cx: &mut App) {
    let results = &mut layer::of(window, cx).results;
    results.requested = None;
    results.wheel = matches!(input, Input::Wheel);
    if let Input::Press(at) = input {
        let on_bar = results.place.as_ref().is_some_and(|p| p.bar.contains(&at));
        results.over_page = on_bar.then_some(at);
        // Undo keeps the next result under the pointer. Once the DM presses the editor
        // again, a short result can return to the header and clear the next control.
        if !on_bar
            && results.spare.is_some()
            && let Some(place) = results.place.as_mut().filter(|p| !p.in_header)
        {
            place.came = None;
        }
    }
}

/// A row of a menu acts, and the menu closes: the bar has nothing there to stay clear of.
pub(super) fn menu_pressed(window: &Window, cx: &mut App) {
    layer::of(window, cx).results.over_page = Some(window.mouse_position());
}

/// The pointer is still where it pressed a menu row or the bar, so the DM pressed nothing below it.
pub(super) fn pressed_over_page(window: &Window, cx: &App) -> bool {
    let at = layer::get(window, cx).and_then(|layers| layers.results.over_page);
    at == Some(window.mouse_position())
}

/// How much of the end of `column` the bar stands over, once the frame is laid out.
pub(super) fn over(column: Bounds<Pixels>, window: &Window, cx: &App) -> Pixels {
    let place = layer::get(window, cx)
        .filter(|layers| !layers.placing_layer)
        .and_then(|layers| layers.results.place.as_ref());
    let place = place.filter(|place| !place.in_header && place.bar.intersects(&column));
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
    pub(super) bar: Rc<super::scroll::BarState>,
    pub(super) list: L,
}

impl<S, L> RenderOnce for Roomy<S, L>
where
    S: Fn() -> Scrolled + 'static,
    L: FnOnce(Pixels) -> AnyElement + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let room = room(&self.id, (self.scrolled)(), px(0.), window, cx);
        self.bar.follow(&self.id, room, window, cx);
        (self.list)(room)
    }
}

/// The room to add under the last row of a column, so that the row can go clear of the bar. After
/// the bar it stays as far as the DM scrolled into it: then nothing moves. A column that has only
/// this room in view draws no rows, so one row's height is left.
pub(super) fn room(
    id: &ElementId,
    (column, from, most): Scrolled,
    foot: Pixels,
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
    kept.set(room.max(foot).min(most).max(px(0.)));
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

/// Whether the DM presses a button of the bar. Ask before the act: it can take the keyboard to
/// another place.
pub(super) fn pressed_in_bar(window: &Window, cx: &App) -> bool {
    let results = layer::get(window, cx).map(|layers| &layers.results);
    let Some((shown, place)) = results.and_then(|r| r.shown.as_ref().zip(r.place.as_ref())) else {
        return false;
    };
    match window.last_input_was_keyboard() {
        true => shown.focus.contains_focused(window, cx),
        false => place.bar.contains(&window.mouse_position()),
    }
}

/// An Undo in the bar takes one result away, and the next older one can have an Undo too. Or it
/// gives its reason in the pane, and the bar goes above that. An Undo on the page does neither.
pub(super) fn undone(window: &Window, cx: &mut App) {
    let at = window.mouse_position();
    let results = &mut layer::of(window, cx).results;
    if let Some(place) = results.place.as_mut() {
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
        .hint("Show recent actions and text from failed Redos")
        .on_click(|_, window, cx| {
            let shown = start(window, cx, true);
            layer::of(window, cx).results.shown = Some(shown);
            window.refresh();
        });
        keeps_keyboard(div()).child(item)
    })
}

/// An owner can report a result long after its message has gone.
pub(super) fn undo_target(order: ResultOrder) -> impl IntoElement {
    super::on_paint(move |bounds, window, cx| {
        if super::fully_visible(bounds, window) {
            layer::of(window, cx).results.undo_buttons.push(order);
        }
    })
}

pub(super) fn shows_undo<V: 'static>(cx: &Context<V>, order: ResultOrder) -> bool {
    layer::for_root(cx).results.undo_buttons.contains(&order)
}

pub(crate) fn report<V: 'static>(
    cx: &Context<V>,
    order: ResultOrder,
    build: impl FnOnce() -> Message,
    dismissed: bool,
) {
    layer::for_root(cx)
        .results
        .collect(order, build, dismissed, false);
}

/// A pane shows a refusal or a question at its foot, where the results lie.
pub(super) fn in_pane<V: 'static>(
    cx: &Context<V>,
    order: ResultOrder,
) -> impl IntoElement + use<V> {
    layer::for_root(cx).results.local.borrow_mut().push(order);
    super::on_prepaint(move |bounds, window, cx| {
        let results = &layer::of(window, cx).results;
        if results.reveal.get() == Some(order) && !super::fully_visible(bounds, window) {
            window.request_autoscroll(bounds);
        }
    })
}

pub(super) fn reveal_in_pane<V: 'static>(cx: &Context<V>, order: ResultOrder) -> bool {
    let results = &layer::for_root(cx).results;
    if !results.local.borrow().contains(&order) {
        return false;
    }
    results.reveal.set(Some(order));
    true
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
    fn pressed_here(&self, place: &Place, window: &Window) -> bool {
        !window.last_input_was_keyboard()
            && self.over_page == Some(window.mouse_position())
            && place.bar.contains(&window.mouse_position())
    }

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

/// The thing lies under the bar or in the gap below it. The gap is one pixel less than `S`, so a bar
/// just above a thing is clear of it.
fn meets(thing: &Bounds<Pixels>, bar: &Bounds<Pixels>) -> bool {
    let gap = size(bar.size.width, bar.size.height + S - px(1.));
    thing.intersects(&Bounds::new(bar.origin, gap))
}

/// The place of the bar. It stays where the last one stood, else it goes to its usual place at
/// the foot, and above each thing in `clear` with room for it there.
fn place(
    bar: Size<Pixels>,
    area: Bounds<Pixels>,
    clear: &[Bounds<Pixels>],
    last: Option<Pixels>,
) -> Bounds<Pixels> {
    let at = |bottom| Bounds::new(point(area.left(), bottom - bar.height), bar);
    let fits = |bar: &Bounds<Pixels>| bar.top() >= area.top();
    let usual = area.bottom();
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
    pub(crate) page: usize,
    /// What Ctrl+Z said. It stands above a result.
    pub(crate) notice: Option<String>,
}

impl RenderOnce for Overlay {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let page = self.page;
        let beside = layer::of(window, cx).results.beside;
        let width = self.width;
        let most = beside.map_or(width, |room| room.min(width));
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
            let place = settle(&mut bar, page, (width, most), area, away, window, cx)?;
            bar.prepaint_at(place, window, cx);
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
    page: usize,
    (page_width, most): (Pixels, Pixels),
    area: Bounds<Pixels>,
    away: f32,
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
        let covers = messages.any(|messages| meets(messages, &stands.bar));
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
    // The Undo has its answer. A later message is of another act.
    results.undone &= !results.fewer;
    let mut clear = std::mem::take(&mut results.clear);
    let open = results.shown.as_ref().is_some_and(|shown| shown.open);
    let over_page = results.over_page == Some(pointer);
    let came = last.as_ref().and_then(|last| last.came);
    // What the wheel moves goes past under the bar.
    let moved = came.is_some_and(|came| results.wheel || !by_key && came.at != pointer);
    let came = came.unwrap_or(Came {
        at: pointer,
        pressed: !by_key && !over_page,
    });
    if moved {
        // The pointer can be on the bar or on its way to it.
        clear = std::mem::take(&mut results.messages);
    } else if came.pressed {
        clear.push(Bounds::centered_at(came.at, size(px(0.), px(0.))).dilate(MIN_TARGET));
    }
    let foot = last.as_ref().filter(|p| !p.in_header);
    let bottom = foot.map(|p| p.bar.bottom());
    // An outside press can release the bar from the foot only when it can go here.
    results.spare = results.spare.filter(|space| {
        !open
            && natural.width.ceil() <= space.size.width.min(most)
            && natural.height <= space.size.height + (XS + HAIRLINE_WIDTH) * 2.
    });
    // A Ctrl+Z notice can go away on the press of Undo. Keep that bar at the foot.
    let spare = results
        .spare
        .filter(|_| !foot.is_some_and(|p| p.came.is_some()));
    // A wheel turn or an Undo in the bar can use up the room below a note.
    // Keep the old column and bottom edge, within the reader's current width.
    let held = foot.filter(|last| {
        (moved || results.pressed_here(last, window)) && last.page_width == page_width
    });
    let current = results.column.take();
    let column = held.map_or(current, |last| {
        let mut room = last.column?;
        if let Some(now) = current.filter(|now| now.left() == room.left()) {
            room.size.width = room.size.width.min(now.size.width);
        }
        Some(room)
    });
    let held = held.is_some();
    let last = last.map(|last| last.bar);
    let tiles = std::mem::take(&mut results.tiles);
    let grid_top = results.grid_top;
    let expands = results.count > 1;
    // The bar does not get smaller under the pointer.
    let wide = last.map_or(natural.width, |last| last.size.width.max(natural.width));
    let wide = if open { most } else { wide.ceil().min(most) };
    let wide = spare.map_or(wide, |space| wide.min(space.size.width));
    let measure = |bar: &mut AnyElement, width: Pixels, window: &mut Window, cx: &mut App| {
        bar.layout_as_root(size(width.into(), MaxContent), window, cx)
    };
    // Both the page and a spare column have their own foot. Stop before
    // the page tools even when the column extends beyond them.
    let mut page_room = area;
    page_room.origin.x += M;
    page_room.size.width -= M;
    page_room.size.height -= Density::Read.row() + S * 3. + SCROLL_BAR_WIDTH;
    let column = column
        .map(|room| room.intersect(&page_room))
        .filter(|room| {
            spare.is_none() && !room.is_empty() && room.size.width >= wide.min(MIN_TARGET * 10.)
        });
    let preferred = column.and_then(|room| {
        let width = wide.min(room.size.width);
        let measured = measure(bar, width, window, cx);
        let at = place(measured, room, &clear, bottom);
        (at.top() >= room.top()
            && at.bottom() <= room.bottom()
            && (held || !tiles.iter().any(|tile| tile.intersects(&at)))
            && !clear.iter().any(|thing| meets(thing, &at)))
        .then_some(at)
    });
    let place = preferred.unwrap_or_else(|| {
        let measured = measure(bar, wide, window, cx);
        if let Some(line) = spare {
            return Bounds::new(
                point(line.left(), line.center().y - measured.height / 2.),
                measured,
            );
        }
        let usual = place(measured, page_room, &clear, bottom);
        // Leave room to unfold the older results at the same bottom edge.
        let full = Bounds::new(
            point(usual.left(), usual.bottom() - list_height()),
            size(most, list_height()),
        );
        // A bar already inside a tall tile can open back over its own
        // button. Below a low tile, reserve the whole list before the press.
        let within = |tile: &Bounds<Pixels>| {
            came.pressed
                && full.contains(&came.at)
                && tile.contains(&came.at)
                && tile.bottom() >= full.bottom()
        };
        if !moved
            && expands
            && tiles
                .iter()
                .any(|tile| tile.intersects(&full) && !within(tile))
            && let Some(top) = tiles.iter().map(|tile| tile.top()).min()
            && top - S - list_height().max(measured.height) >= grid_top
        {
            return place(measured, page_room, &clear, Some(top - S));
        }
        usual
    });
    if last != Some(place) {
        // What the bar covers was laid out before it.
        super::refresh_next_frame(window);
    }
    let results = &mut layer::of(window, cx).results;
    results.place = Some(Place {
        page,
        foot: area.bottom(),
        bar: place,
        in_header: spare.is_some(),
        column: preferred.and(column),
        page_width,
        came: Some(came),
        newest: results.newest,
    });
    // A header only has room for the fade. A bar at the foot also rises into place.
    let rise = if spare.is_some() { px(0.) } else { S * away };
    Some(place.origin + point(px(0.), rise))
}

fn list_height() -> Pixels {
    (Density::Read.row() + S) * 4. + S * 2.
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
        .when(open, |bar| bar.max_h(list_height()))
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
    let local = results
        .local
        .get_mut()
        .iter()
        .copied()
        .max()
        .unwrap_or_default();
    let asks = local > results.told;
    results.told = results.told.max(local);
    let available = lines.keys().copied().max();
    results.fewer = lines.len() < results.count;
    results.count = lines.len();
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
            _ => crate::design::count(count, "older result", "older results"),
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

    /// Things of a page that go past under a bar, and messages that come under it.
    #[derive(Clone, Copy, Default)]
    struct Under {
        tile: Option<Pixels>,
        message: Option<Pixels>,
    }

    #[test]
    fn the_bar_stands_still_until_a_message_comes_under_it() {
        use crate::fixtures::Seed;
        use crate::gui::harness::{Shell, pointer};
        use crate::gui::kit;
        let under = Rc::new(Cell::new(Under::default()));
        // Each act, and whether it has an Undo.
        let acts = Rc::new(RefCell::new(Vec::<(ResultOrder, bool)>::new()));
        let (now, done) = (under.clone(), acts.clone());
        let mut shell = Shell::new("result-bar-stands", Seed::Empty);
        shell.show_preview(Rc::new(move |_, window, cx| {
            for (order, undo) in done.borrow().iter().copied() {
                let done = done.clone();
                addition(window, cx, order, || {
                    let message = Message::new(crate::design::Tone::Info, "Done.");
                    let undone = move |window: &mut Window, cx: &mut App| {
                        done.borrow_mut().retain(|(other, _)| *other != order);
                        window.blur(cx);
                    };
                    match undo {
                        true => {
                            message.action(kit::undo_button(Button::quiet("undo", "Undo"), undone))
                        }
                        false => message,
                    }
                });
            }
            let done = done.clone();
            let act = Button::quiet("act", "Act").on_click(move |_, window, _| {
                done.borrow_mut().push((ResultOrder::issue(), false));
                window.refresh();
            });
            let thing = |top: Pixels| div().absolute().left_0().top(top).w_full().h(px(40.));
            let Under { tile, message } = now.get();
            div()
                .relative()
                .size_full()
                .child(act)
                .children(tile.map(|top| thing(top).child(keep_clear())))
                .children(message.map(|top| thing(top).child(keep_messages_clear())))
                .into_any_element()
        }));
        let put = |shell: &mut Shell, now| {
            under.set(now);
            shell.update_and_notify(|_| {});
            shell.settle();
        };
        let at = |top| Under {
            tile: Some(top),
            message: None,
        };
        let top = shell.expect_unclipped("Act").top();
        // The wheel turns where the pointer pressed, and moves the foot of a tile past under the bar.
        let page = shell.expect_unclipped("Act").center();
        shell.click("Act");
        let bar = shell.expect_unclipped("Window results");
        let step = gpui::ScrollDelta::Pixels(point(px(0.), px(-20.)));
        for up in [30., 0., -30.] {
            shell.scroll(page, step, Default::default());
            put(&mut shell, at(bar.top() - top + px(up)));
            assert_eq!(shell.expect_unclipped("Window results"), bar, "{up}");
        }
        // A key can bring a control under it, so then it goes above the tile.
        put(&mut shell, at(bar.top() - top));
        shell.press("f15");
        put(&mut shell, at(bar.top() - top));
        let above = shell.expect_unclipped("Window results");
        assert!(above.bottom() <= bar.top(), "{above:?} over {bar:?}");
        put(&mut shell, Under::default());
        // The pointer rests on the bar. A message comes close below it, or under it after the Undo
        // of an older result: the bar closes, and does not go away from the pointer.
        for older in [false, true] {
            if older {
                acts.borrow_mut().push((ResultOrder::issue(), true));
            }
            shell.click("Act");
            shell.expect_unclipped("Window results");
            if older {
                shell.click("id:older-results");
                shell.click("id:undo");
                assert!(acts.borrow().iter().all(|(_, undo)| !undo), "the Undo");
            }
            let bar = shell.expect_unclipped("Window results");
            shell.pointer_batch(vec![pointer::hover(bar.center())]);
            let below = if older { px(-10.) } else { px(4.) };
            let message = Under {
                tile: None,
                message: Some(bar.bottom() - top + below),
            };
            put(&mut shell, message);
            if older {
                shell.expect_no_target("Window results", "a message after the Undo");
            } else {
                shell.expect_no_target("Window results", "a message in its gap");
            }
            put(&mut shell, Under::default());
        }
        // An Undo by key takes the keyboard away, and the next older result still comes.
        acts.borrow_mut().push((ResultOrder::issue(), true));
        shell.update_and_notify(|_| {});
        let at = shell.expect_unclipped("id:undo");
        let reached = (0..40).any(|_| {
            shell.press("tab");
            kit::probe::focused().is_some_and(|(focus, _)| focus == at)
        });
        assert!(reached, "Tab reaches the Undo");
        shell.press("enter");
        assert!(
            acts.borrow().iter().all(|(_, undo)| !undo),
            "the Undo by key"
        );
        shell.expect_unclipped("Window results");
    }

    #[test]
    fn a_picker_needs_no_scroll_room_for_a_result_behind_it() {
        use crate::fixtures::Seed;
        use crate::gui::{harness, kit};
        use splat_content::matching::choices::ChoiceList;
        use std::sync::LazyLock;

        static CHOICES: LazyLock<ChoiceList<String>> = LazyLock::new(|| {
            ChoiceList::new((0..100).map(|n| (format!("key-{n}"), format!("Ford {n:02}"), None)))
        });
        let views = harness::layouts("picker-over-result", Seed::Empty, |shell| {
            let order = ResultOrder::issue();
            shell.show_preview(Rc::new(move |_, window, cx| {
                addition(window, cx, order, || {
                    Message::new(crate::design::Tone::Info, "Added a journey.")
                });
                let source = kit::picker::Indexed::new(|_: &SplatRoot| Some(((), &*CHOICES)));
                let picker = kit::Picker::new("ford", "Ford", source, cx)
                    .placeholder("Choose a ford")
                    .stacked_rows(crate::gui::theme::FORM_WIDTH);
                div().size_full().child(picker).into_any_element()
            }));
            shell.settle();
            let bar = shell.expect_unclipped("Window results");
            shell.click("id:ford");
            shell.expect_focus("Find in Ford");
            let list = shell.expect_unclipped("Ford choices");
            assert!(list.intersects(&bar), "{list:?} must cross {bar:?}");
            shell.capture_layout("picker-over-result");
            shell.fixture_text("Ford 99");
            shell.settle();
            shell.capture_layout("picker-one-match");
            shell.expect_unclipped("Ford 99");
            shell.press("escape");
            shell.turn_wheel(list.center(), -5000.);
            shell.settle();
            let last = shell.expect_unclipped("Ford 99");
            assert!(last.bottom() >= list.bottom() - S, "{last:?} in {list:?}");
            shell.press("escape");
            shell.expect_unclipped("Window results");
            list.size.height
        });
        assert!(views.minimum < views.compact && views.compact < views.desktop);
        assert!(views.desktop < views.tall && views.tall == views.full_4k);
    }

    /// The DM presses a row or a button, and the list shows the row that the act asks for.
    #[test]
    fn a_row_that_the_dm_did_not_press_comes_into_view() {
        use crate::fixtures::Seed;
        use crate::gui::harness::Shell;
        use crate::gui::kit;
        const ROW: f32 = 30.;
        let handle = gpui::UniformListScrollHandle::new();
        let height = Rc::new(Cell::new(px(780.)));
        let asks = Rc::new(Cell::new(None::<usize>));
        let undo = Rc::new(Cell::new(None::<ResultOrder>));
        let (list, high, ask, act) = (handle.clone(), height.clone(), asks.clone(), undo.clone());
        let mut shell = Shell::new("list-row-asked", Seed::Empty);
        shell.show_preview(Rc::new(move |_, window, cx| {
            let older = ResultOrder::default();
            for order in act.get().into_iter().chain([older]) {
                let (ask, act, list) = (ask.clone(), act.clone(), list.clone());
                addition(window, cx, order, || {
                    let message = Message::new(crate::design::Tone::Info, "Done.");
                    let press = move |_: &mut Window, _: &mut App| {
                        act.set(None);
                        let row = ask.get().expect("the row");
                        list.scroll_to_item(row, gpui::ScrollStrategy::Nearest);
                    };
                    let button = Button::quiet("undo", "Undo");
                    message.action(kit::undo_button(button, press))
                });
            }
            let (rows, high_now) = (list.clone(), high.clone());
            let rows = move |range: Range<usize>, _: &mut Window, _: &mut App| {
                let row = |at: usize| {
                    let (rows, high) = (rows.clone(), high_now.clone());
                    let press = move |_: &gpui::ClickEvent, window: &mut Window, _: &mut App| {
                        high.set(px(400.));
                        rows.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
                        window.refresh();
                    };
                    let row = Button::quiet(("row", at), format!("Row {at}")).on_click(press);
                    div().h(px(ROW)).child(row)
                };
                range.map(row).collect()
            };
            let list = kit::virtual_list::uniform_column("rows", &list, 100, rows);
            div().h(high.get()).child(list).into_any_element()
        }));
        let row_of = |at: Pixels| {
            let offset = handle.0.borrow().base_handle.offset().y;
            let top = handle.0.borrow().base_handle.bounds().top();
            (f32::from(at - top - offset) / ROW) as usize
        };
        // The row behind the Undo comes clear of the older result that takes its place.
        undo.set(Some(ResultOrder::issue()));
        shell.update_and_notify(|_| {});
        let button = shell.expect_unclipped("id:undo").center();
        let row = row_of(button.y);
        asks.set(Some(row));
        shell.click_at(button);
        assert_eq!(undo.get(), None, "the Undo");
        let bar = shell.expect_unclipped("Window results");
        let shown = shell.expect_unclipped(&format!("Row {row}"));
        assert!(shown.bottom() <= bar.top(), "{shown:?} behind {bar:?}");
        // The press makes the list lower than the row.
        shell.wait(Duration::from_secs(9));
        shell.pointer_batch(vec![crate::gui::harness::pointer::hover(point(
            px(700.),
            px(20.),
        ))]);
        shell.wait(Duration::from_secs(9));
        let row = format!("Row {}", row_of(px(600.)));
        shell.click(&row);
        assert_eq!(height.get(), px(400.), "the press");
        shell.expect_unclipped(&row);
    }
}
