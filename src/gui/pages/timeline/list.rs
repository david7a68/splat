//! The list of events: one row each, drawn only while it is on screen.
use super::pickers::session_words;
use crate::design::memo::{Memo, Revision};
use crate::gui::kit::WithTooltip as _;
use crate::gui::kit::list_place::Scroller as _;
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, MIN_TARGET, S, Type, TypeFace as _, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{Passage, row_words, short_session};
use crate::timeline::{Event, Kind, Moment, Shape, kind_icon};
use crate::trackers::ledger::NoticeRef;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ListState, ParentElement, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Marks {
    due: HashMap<usize, Vec<usize>>,
    next: Option<(u64, usize)>,
}

impl Marks {
    fn of(root: &mut SplatRoot) -> Arc<Self> {
        let (book, trackers) = (&root.app.timeline, &root.app.trackers);
        let key = (book.shape_revision(), trackers.revision());
        root.pages
            .timeline
            .marks
            .get_or(key, || {
                let mut marks = Self::default();
                if trackers.fault().is_some() {
                    return Arc::new(marks);
                }
                let mut due = HashSet::new();
                for (index, row) in trackers.due_rows.iter().enumerate() {
                    if let NoticeRef::Day { day, .. } = &row.notice.id
                        && let Some(at) = book.shape().day_mark_row(*day)
                    {
                        marks.due.entry(at).or_default().push(index);
                        due.insert(&row.notice.key);
                    }
                }
                marks.next = trackers
                    .rules
                    .day_marks
                    .iter()
                    .enumerate()
                    .filter(|(_, mark)| {
                        !due.contains(&mark.key)
                            && !trackers.state.finished_days.contains_key(&mark.key)
                    })
                    .filter_map(|(i, mark)| Some((trackers.next_day(mark)?, i)))
                    .min();
                Arc::new(marks)
            })
            .clone()
    }

    fn links(&self, root: &SplatRoot, at: usize, cx: &Context<SplatRoot>) -> Vec<kit::Link> {
        let trackers = &root.app.trackers;
        let link = |key, words: String, notice: NoticeRef| {
            kit::Link::new(key, words)
                .small()
                .wrap()
                .on_click(kit::clicked(cx, move |root| {
                    super::super::trackers::show(root, Some(notice.clone()))
                }))
        };
        let mut links = Vec::new();
        for &index in self.due.get(&at).into_iter().flatten() {
            let row = &trackers.due_rows[index];
            let key = ElementId::Name(format!("timeline-mark-{index}").into());
            links.push(link(
                key,
                format!("Due: {}", row.short),
                row.notice.id.clone(),
            ));
        }
        if at + 1 == root.app.timeline.events().len()
            && let Some((day, index)) = self.next
            && let Some(mark) = trackers.rules.day_marks.get(index)
            && let Ok(def) = &mark.def
        {
            let words = format!("Coming up: {}, Day {day}", def.title());
            let notice = NoticeRef::Day {
                mark: mark.key.clone(),
                day,
            };
            links.push(link("timeline-next-mark".into(), words, notice));
        }
        links
    }
}

pub(super) type KeptMarks = Memo<(Revision, Revision), Arc<Marks>>;

fn view(root: &mut SplatRoot) -> Option<Arc<Vec<usize>>> {
    root.app.timeline_page.view(&root.app.timeline)
}

fn row_of(root: &mut SplatRoot, id: &str) -> Option<usize> {
    let at = root.app.timeline.position(id)?;
    view(root)?.binary_search(&at).ok()
}

pub(super) fn open_row(root: &mut SplatRoot) -> Option<usize> {
    let open = root.app.timeline_page.selected.clone()?;
    row_of(root, &open)
}

pub(super) fn focus_row(
    root: &mut SplatRoot,
    id: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(row) = row_of(root, id) {
        keys(root).track_active(root, row);
        super::focus_list(root, window, cx);
    }
}

fn event_id(root: &mut SplatRoot, row: usize) -> Option<String> {
    let at = *view(root)?.get(row)?;
    Some(root.app.timeline.events().get(at)?.id.clone())
}

pub(super) fn keys(root: &mut SplatRoot) -> kit::Keys<SplatRoot> {
    let count = view(root).map_or(0, |rows| rows.len());
    let page = root.pages.timeline.column.as_ref().map_or(10, |(_, list)| {
        let first = first_whole(list);
        let bottom = list.viewport_bounds().bottom();
        let shown = (first..count)
            .take_while(|&row| {
                list.bounds_for_item(row)
                    .is_some_and(|b| b.bottom() <= bottom)
            })
            .count();
        shown.max(1)
    });
    let start = super::open_event(root);
    let beside = !root.app.timeline_page.narrow && start.is_some();
    kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.timeline.list,
        index,
        |root: &mut SplatRoot, row, _, cx| {
            let Some(id) = event_id(root, row) else {
                return false;
            };
            root.app.timeline_page.open_match(id, &root.app.timeline);
            cx.notify();
            true
        },
    )
    .start_at(start)
    .with_reader(beside, |root| {
        let app = &mut root.app;
        if app
            .timeline_page
            .selected
            .as_ref()
            .is_some_and(|id| app.timeline.event_unsaved(id))
        {
            app.timeline
                .acts
                .refuse("Kept the event open because it had unsaved changes.");
            return false;
        }
        true
    })
    .commands(commands)
}

fn index(root: &mut SplatRoot) -> std::rc::Rc<kit::RowIndex> {
    let Some(view) = view(root) else {
        return Default::default();
    };
    let events = root.app.timeline.events();
    let id = |&at: &usize| Some(SharedString::from(events.get(at)?.id.clone()));
    let index = &mut root.pages.timeline.index;
    index.of(&view, |rows| rows.iter().map(id).collect())
}

/// Consume the request even when the form covers the list. The next act
/// can then replace it in the list itself.
pub(super) fn take_target(root: &mut SplatRoot) -> Option<usize> {
    let app = &mut root.app;
    let id = app.timeline_page.take_reveal(&mut app.timeline)?;
    let row = row_of(root, &id)?;
    keys(root).track_active(root, row);
    Some(row)
}

pub(crate) fn render(
    root: &mut SplatRoot,
    target: Option<usize>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(rows) = view(root) else {
        let list = &mut root.pages.timeline.list;
        return list
            .loading(kit::reading("Searching events…"), window, cx)
            .into_any_element();
    };
    if rows.is_empty() {
        root.pages.timeline.last_list = None;
        if root.app.timeline.unreadable().is_some() {
            return div().into_any_element();
        }
        let all = kit::Link::new("timeline-show-all", "Show all events").on_click(kit::clicked(
            cx,
            |root| {
                root.app.timeline_page.filters = Default::default();
            },
        ));
        let filters = &root.app.timeline_page.filters;
        if !filters.search.trim().is_empty() {
            let more = filters.kind != 0 || filters.session.is_some();
            return kit::NoMatches::new(super::SEARCH, "events", &filters.search)
                .link(more.then_some(all))
                .into_any_element();
        }
        return kit::empty_state(
            icons::TIMELINE,
            crate::design::no_matches!(heading "events"),
            "Clear the filters to see the whole timeline.",
            Some(all),
        )
        .into_any_element();
    }
    let scroll = follow_place(root, &rows, target);
    let wants = wants_gap(root, &scroll, window, cx);
    let near = wants.and_then(|_| nearest(&scroll, window.mouse_position()));
    let edges = std::mem::take(&mut root.pages.timeline.gaps.edges);
    let gap = wants.zip(near);
    let gap =
        gap.and_then(|(why, near)| gap_at(root, why, near, &edges.borrow(), &scroll, window, cx));
    let first = first_whole(&scroll);
    let named = named_row(&scroll);
    let place = place_line(root, &rows, (first > 0).then_some(named));
    let marks = Marks::of(root);
    let (open, book) = (&root.app.timeline_page.selected, &root.app.timeline);
    // The first frame of a window has no key context to ask.
    let drawn = window.focused(cx).is_some_and(|at| at.is_rendered(window));
    let typing = drawn && kit::field::in_context(super::detail::LENGTH, window);
    let holds = typing || root.ctx.get(crate::gui::PRESSED).is_some();
    let warned = &mut root.pages.timeline.warned;
    // On release another event can already be open. It is the row we left that can grow.
    let mut grown = None;
    if !holds || warned.is_none() {
        let warning = |id: &str| {
            book.position(id)
                .filter(|&at| book.events()[at].time_not_read())
        };
        let now = open.as_deref().and_then(warning);
        if let Some((id, false)) = warned {
            grown = if Some(&*id) == open.as_ref() {
                now
            } else {
                warning(id)
            };
        }
        *warned = open.as_ref().map(|id| (id.clone(), now.is_some()));
    }
    let grown = grown.and_then(|at| rows.binary_search(&at).ok());
    let target = target.or(grown.filter(|&row| shows_whole(&scroll, row) == Some(true)));
    let keys = keys(root);
    if keys.active(root).is_none() && open_row(root).is_none() {
        keys.suggest(root, Some(first), false);
    }
    let row_keys = keys.clone();
    let entity = cx.entity();
    let draw = move |row: usize, window: &mut gpui::Window, app: &mut gpui::App| {
        entity.update(app, |root, cx| {
            let previous = row.checked_sub(1).map(|before| rows[before]);
            row_element(
                root,
                rows[row],
                previous,
                (&row_keys, row),
                &marks,
                window,
                cx,
            )
        })
    };
    let list = keys.measured("timeline-list", "Events", root, &scroll, draw, cx);
    let follow = kit::on_prepaint(move |_, window, _| {
        // The gap comes from the rows of the last frame. A row that was not measured then can stand
        // at the pointer now.
        if wants.is_some() && nearest(&scroll, window.mouse_position()) != near {
            kit::refresh_next_frame(window);
        }
        if let Some(row) = target {
            match shows_whole(&scroll, row) {
                Some(true) => {}
                Some(false) => {
                    kit::virtual_list::reveal(&scroll, row);
                    kit::refresh_next_frame(window);
                }
                None => {
                    scroll.show(row.saturating_sub(1), 0., None);
                    kit::refresh_next_frame(window);
                }
            }
        }
        if first_whole(&scroll) != first || named_row(&scroll) != named {
            kit::refresh_next_frame(window);
        }
    });
    let list = div()
        .id("timeline-gaps")
        .relative()
        .flex_1()
        .min_h_0()
        .child(list)
        .child(follow)
        .children(gap)
        .children(if root.pages.timeline.after().is_some() {
            super::choices(root, window, cx)
        } else {
            None
        })
        .on_mouse_move(|_, window, _| window.refresh())
        .on_hover(|_, window, _| window.refresh())
        .on_drop(cx.listener(drop_event));
    kit::v_flex()
        .size_full()
        .child(place)
        .child(list)
        .into_any_element()
}

/// None: the row is not laid out.
fn shows_whole(scroll: &ListState, row: usize) -> Option<bool> {
    let (row, view) = (scroll.bounds_for_item(row)?, scroll.viewport_bounds());
    Some(row.top() >= view.top() && row.bottom() <= view.bottom())
}

/// The day and session of a row, on a line of their own: a row that gets to the top of the list
/// shows the same words as before. The line has its room also when it is empty. `row` is none at the
/// start of the list, where the first row says it itself.
fn place_line(root: &SplatRoot, rows: &[usize], row: Option<usize>) -> AnyElement {
    let line = kit::h_flex()
        .id("timeline-place")
        .flex_none()
        .h(Type::Small.line_px() + XS)
        .pb(XS)
        .pl(MIN_TARGET + XS + FOCUS_WIDTH + S)
        .gap(S);
    let Some(row) = row else {
        return line.into_any_element();
    };
    let at = rows[row.min(rows.len() - 1)];
    let (book, muted) = (&root.app.timeline, colors().muted);
    let day = book.shape().days[at];
    let day = (day > 0).then(|| format!("Day {day}"));
    let session = session_label(root, &book.events()[at]);
    let words: Vec<_> = day.into_iter().chain(session).collect();
    if words.is_empty() {
        return line.into_any_element();
    }
    let words = kit::text::one_line(Type::Small, muted, words.join(" · "));
    line.child(kit::icon(kind_icon(Kind::Day), Type::Name, muted))
        .child(words.min_w_0())
        .into_any_element()
}

#[derive(Default)]
pub(super) struct Gaps {
    edges: Rc<RefCell<HashMap<usize, Pixels>>>,
    /// Where the last insertion line ended.
    right: Option<Pixels>,
    press: Rc<Cell<Point<Pixels>>>,
    drag: Option<DragState>,
}

struct Drag(String);
enum DragState {
    Pressed(Arc<Shape>),
    Moving(Arc<Shape>),
}

pub(super) fn follow_drag(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let state = &mut root.pages.timeline.gaps;
    let Some(drag) = &state.drag else {
        return;
    };
    if !root.pages.timeline.shown {
        cx.stop_active_drag(window);
        root.app.timeline.acts.refuse("Move cancelled.");
        state.drag = None;
    } else if !cx.has_active_drag() {
        if matches!(drag, DragState::Moving(_)) {
            root.app.timeline.acts.refuse("Move cancelled.");
        }
        state.drag = None;
    } else if let DragState::Pressed(order) = drag
        && (window.mouse_position() - state.press.get()).magnitude() >= 4.
    {
        state.drag = Some(DragState::Moving(order.clone()));
    }
}

pub(super) fn below(root: &mut SplatRoot, id: &str) -> Option<Pixels> {
    let row = row_of(root, id)?;
    let (_, list) = root.pages.timeline.column.as_ref()?;
    Some(list.bounds_for_item(row)?.bottom() - list.viewport_bounds().top())
}

/// The gap before row n, in the filtered view. Only measured rows are candidates.
fn nearest(list: &ListState, point: Point<Pixels>) -> Option<(usize, Pixels)> {
    let view = list.viewport_bounds();
    if !view.contains(&point) {
        return None;
    }
    let first = list.logical_scroll_top().item_ix;
    for row in first..list.item_count() {
        let bounds = list.bounds_for_item(row)?;
        if point.y <= bounds.bottom() {
            return Some(if point.y < bounds.center().y {
                (row, bounds.top())
            } else {
                (row + 1, bounds.bottom())
            });
        }
    }
    None
}

fn drop_event(root: &mut SplatRoot, drag: &Drag, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let state = &mut root.pages.timeline;
    let Some(DragState::Moving(order)) = state.gaps.drag.take() else {
        return;
    };
    let target = state
        .column
        .as_ref()
        .and_then(|(_, list)| nearest(list, window.mouse_position()));
    // Return the keyboard while the old rows are still current. A successful
    // move asks to reveal this same event in its new place.
    focus_row(root, &drag.0, window, cx);
    if let Some((row, _)) = target {
        let after = row.checked_sub(1).and_then(|n| event_id(root, n));
        super::place(root, &drag.0, after.as_deref(), &order);
    } else {
        root.app.timeline.acts.refuse("Move cancelled.");
    }
    cx.notify();
}

/// Why the page shows the gap at the pointer.
#[derive(Clone, Copy, PartialEq)]
enum Wants {
    Drop,
    /// The pointer is on the spine.
    Plus,
}

/// A drag at the edge of the list also scrolls it.
fn wants_gap(
    root: &SplatRoot,
    list: &ListState,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<Wants> {
    let mouse = window.mouse_position();
    let view = list.viewport_bounds();
    if !matches!(root.pages.timeline.gaps.drag, Some(DragState::Moving(_))) {
        // Saving can replace the list, and it has no place before its first frame.
        let spine = view.size.height == px(0.) || mouse.x <= view.left() + MIN_TARGET + S * 2.;
        let mouse = !window.last_input_was_keyboard() && !kit::menu::any_open(window, cx);
        return (spine && mouse).then_some(Wants::Plus);
    }
    if view.contains(&mouse) {
        let top = list.logical_scroll_top();
        let up =
            mouse.y < view.top() + MIN_TARGET && (top.item_ix > 0 || top.offset_in_item > px(0.));
        let down = mouse.y > view.bottom() - MIN_TARGET
            && list
                .bounds_for_item(list.item_count() - 1)
                .is_none_or(|b| b.bottom() > view.bottom());
        if up || down {
            list.scroll_by(if up { -XS } else { XS });
            kit::refresh_next_frame(window);
        }
    }
    Some(Wants::Drop)
}

fn gap_at(
    root: &mut SplatRoot,
    wants: Wants,
    (gap, y): (usize, Pixels),
    edges: &HashMap<usize, Pixels>,
    list: &ListState,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let view = list.viewport_bounds();
    let y = y - view.top();
    let beside = [gap.checked_sub(1), Some(gap)].into_iter().flatten();
    let right = beside.filter_map(|row| edges.get(&row)).max().copied();
    // The rows at the pointer came with this frame. The next one knows where their words end, and
    // the line keeps its width until then.
    let last = &mut root.pages.timeline.gaps.right;
    let right = right.unwrap_or_else(|| {
        kit::refresh_next_frame(window);
        last.unwrap_or(view.left() + MIN_TARGET).min(view.right())
    });
    *last = Some(right);
    let line = div()
        .absolute()
        .top(y)
        .left_0()
        .w(right - view.left())
        .h(HAIRLINE_WIDTH)
        .bg(colors().accent);
    let overlay = div()
        .absolute()
        .inset_0()
        .child(kit::target(line, "Insertion line"));
    if wants == Wants::Drop {
        return Some(overlay);
    }
    if gap == list.item_count() || y < MIN_TARGET / 2. || y > view.size.height - MIN_TARGET / 2. {
        return None;
    }
    let id = event_id(root, gap.checked_sub(1)?)?;
    let anchor = super::Held::after(id, &root.app.timeline);
    let add = kit::IconButton::new("timeline-insert", icons::ADD, "Add event after…")
        .in_line()
        .on_click(cx.listener(move |root, _, window, cx| {
            super::choose(root, anchor.clone(), super::KINDS, window, cx);
        }));
    Some(
        overlay.child(
            div()
                .absolute()
                .left_0()
                .top(y - MIN_TARGET / 2.)
                .bg(colors().raised)
                .block_mouse_except_scroll()
                .child(add),
        ),
    )
}

/// The rows this near to the view are measured, so a turn of the wheel that is not longer brings no
/// row whose height is a guess. A row with notes is much higher than the guess, and the rows would
/// jump. A longer turn can still jump.
const MEASURED: Pixels = px(400.);

fn first_whole(list: &ListState) -> usize {
    let top = list.logical_scroll_top();
    (top.item_ix + usize::from(top.offset_in_item > XS)).min(list.item_count().saturating_sub(1))
}

/// The row that the line above the list is about: the top one, while a line of its words shows.
fn named_row(list: &ListState) -> usize {
    let top = list.logical_scroll_top().item_ix;
    let left = |row: gpui::Bounds<Pixels>| row.bottom() - list.viewport_bounds().top();
    let line = Type::Small.line_px() + XS;
    match list.bounds_for_item(top) {
        Some(row) if left(row) < line => first_whole(list),
        _ => top.min(list.item_count().saturating_sub(1)),
    }
}

/// Keep the reader's place when the events or the filters change.
fn follow_place(
    root: &mut SplatRoot,
    rows: &Arc<Vec<usize>>,
    mut reveal: Option<usize>,
) -> ListState {
    let filters = root.app.timeline_page.filters.clone();
    let campaign = root.app.campaigns.active_id();
    let key = kit::PlaceKey::new("timeline-list", campaign).view(&filters);
    let last = root.pages.timeline.last_list.take();
    if reveal.is_none()
        && let Some((_, top)) = last.filter(|(old, _)| *old != filters)
    {
        root.pages.timeline.list.reset();
        let open = open_row(root);
        let new = root.pages.lists.place(&key).is_none();
        if open.is_some() || new {
            let near = rows.partition_point(|at| *at < top).min(rows.len() - 1);
            let row = open.unwrap_or(near);
            keys(root).track_active(root, row);
            reveal = Some(row);
        }
    }
    let events = root.app.timeline.events();
    let column = &mut root.pages.timeline.column;
    column.take_if(|(kept, _)| !Arc::ptr_eq(kept, rows));
    let changed = column.is_none();
    let (_, scroll) = column.get_or_insert_with(|| {
        (
            rows.clone(),
            ListState::new_with_height_hint(
                rows.len(),
                gpui::ListAlignment::Top,
                MEASURED,
                Some(Density::Read.row()),
            ),
        )
    });
    let order = rows.iter().map(|&at| kit::RowKey::of(&events[at].id));
    root.pages.lists.measured(&key, scroll, changed, order);
    if let Some(row) = reveal
        && !root.app.timeline_page.focus_title
    {
        scroll.show(row.saturating_sub(1), 0., None);
    }
    let top = scroll.top(Some(rows.len())).map_or(0, |(row, _)| row);
    let top = rows[top.min(rows.len() - 1)];
    root.pages.timeline.last_list = Some((filters, top));
    scroll.clone()
}

pub(super) fn delete_event(
    root: &mut SplatRoot,
    id: &str,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) {
    // Name the surviving row while its id is available. It keeps the
    // keyboard when the menu closes, even if the new search takes a frame.
    if let Some(row) = row_of(root, id)
        && let Some(rows) = view(root)
    {
        let next = (row + 1 < rows.len())
            .then_some(row + 1)
            .or_else(|| row.checked_sub(1));
        if let Some(next) = next {
            keys(root).track_active(root, next);
        } else {
            root.pages.timeline.list.reset();
        }
    }
    let app = &mut root.app;
    if !app.timeline.remove(id, app.sessions.mentioning(id)) {
        cx.notify();
        return;
    }
    if app.timeline_page.selected.as_deref() == Some(id) {
        app.timeline_page.selected = None;
    }
    cx.notify();
    super::focus_list(root, window, cx);
}

fn commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let (Some(rows), Some(row)) = (view(root), row_of(root, id)) else {
        return Vec::new();
    };
    let (at, book) = (rows[row], &root.app.timeline);
    let (events, event) = (book.events(), &book.events()[at]);
    let move_one = |up: bool, action, words| {
        let order = book.shape();
        let next = if up { at.checked_sub(1) } else { Some(at + 1) };
        let next = next.filter(|next| *next < events.len());
        let hidden = next.is_some_and(|next| rows.binary_search(&next).is_err());
        let hidden = hidden.then_some("The next event is hidden. Clear the filters first.");
        let after = if up { at.checked_sub(2) } else { next };
        let after = after.map(|after| events[after].id.clone());
        let id = id.to_owned();
        kit::RowCommand::keyed(action, words, move |root: &mut SplatRoot, _, cx| {
            super::place(root, &id, after.as_deref(), &order);
            cx.notify();
        })
        .blocked(kit::key_list::move_blocked(up, next.is_none()).or(hidden))
    };
    let anchor = super::Held::after(id.to_owned(), book);
    let renamed = id.to_owned();
    let (copied, removed) = (id.to_owned(), id.to_owned());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            super::copy_words(false, event.kind),
            move |root: &mut SplatRoot, window, cx| super::copy_event(root, &copied, window, cx),
        ),
        kit::RowCommand::rename(move |root: &mut SplatRoot, _, cx| {
            root.app
                .timeline_page
                .open_match(renamed.clone(), &root.app.timeline);
            root.app.timeline_page.focus_title = true;
            root.app.timeline.start_rename(&renamed);
            cx.notify();
        }),
        kit::RowCommand::keyed(
            kit::RowAction::Alternate,
            "Add event after…",
            move |root, window, cx| {
                super::choose(root, anchor.clone(), super::KINDS, window, cx);
            },
        ),
        move_one(true, kit::RowAction::Earlier, "Move up"),
        move_one(false, kit::RowAction::Later, "Move down"),
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete event",
            move |root: &mut SplatRoot, window, cx| delete_event(root, &removed, window, cx),
        )
        .blocked(book.delete_blocked(id)),
    ]
}

/// The first session of an event, and the last one of a fight that went on in another.
fn session_label(root: &SplatRoot, event: &Event) -> Option<String> {
    let name = |id| Some(short_session(&session_words(root, id)?).to_owned());
    let first = event
        .session
        .map(|id| name(id).unwrap_or_else(|| "Missing session".into()));
    let Some(last) = event.sessions().skip(1).flatten().last() else {
        return first;
    };
    Some(format!(
        "Started in {} · Continued in {}",
        first.as_deref().unwrap_or("No session"),
        name(last).as_deref().unwrap_or("a missing session")
    ))
}

// A short lead or ending can stay with the match even in a narrow row.
const SHORT_CONTEXT: usize = crate::matching::MATCH_LINE_WIDTH / 3;

/// Keep the day and the match together. The context on either side gives way at its far end.
fn search_line(day: Option<String>, hit: Passage, window: &Window) -> gpui::Div {
    let line = |words: &str| kit::text::one_line(Type::Body, colors().text, words.to_owned());
    // Share spare room equally. A short side gives the other all the room it does not use.
    let context = |label: gpui::Div, words: &str| {
        label
            .flex_1()
            .min_w_0()
            .max_w(kit::measure::width(window, Type::Body, words))
    };
    let before = &hit.words[..hit.found.start];
    let end = if hit.words.len() - hit.found.end <= SHORT_CONTEXT {
        hit.words.len()
    } else {
        hit.found.end
    };
    let found = &hit.words[hit.found.start..end];
    let after = &hit.words[end..];
    let lead = kit::text::path_line(Type::Body, colors().text, before.to_owned()).text_right();
    let words = kit::h_flex()
        .min_w_0()
        .child(context(lead, before))
        .child(line(found).flex_none().max_w_full())
        .children((!after.is_empty()).then(|| context(line(after), after)));
    kit::h_flex()
        .max_w_full()
        .children(day.map(|day| line(&day).flex_none()))
        .child(words)
}

/// A search hit takes precedence over the opening line of an event.
fn preview(root: &SplatRoot, at: usize, window: &Window) -> Option<AnyElement> {
    let book = &root.app.timeline;
    let event = &book.events()[at];
    let hit = root
        .app
        .timeline_page
        .passage(book, at)
        .map(|(_, line)| line);
    let links = |line: &str| line.contains("[[") || line.contains("](");
    let matching = hit.as_ref().is_some_and(|hit| !hit.found.is_empty());
    let shown;
    let line = match hit {
        Some(hit) => {
            let day = hit.day.map(|day| format!("Day {day} · "));
            // With a short lead the ordinary label already keeps the match in view.
            if hit.found.start > SHORT_CONTEXT && !links(&hit.words) {
                return Some(search_line(day, hit, window).into_any_element());
            }
            shown = day.unwrap_or_default() + &hit.words;
            shown.as_str()
        }
        None if matches!(event.kind, Kind::Event | Kind::Encounter | Kind::Day) => {
            event.notes.lines().next()?
        }
        None => return None,
    };
    let marks = |c: char| matches!(c, '-' | '*' | '+' | '#') || c.is_whitespace();
    let line = line.trim_start_matches(marks);
    if line.is_empty() {
        return None;
    }
    if links(line) {
        let key = ElementId::Name(format!("timeline-note-{}", event.id).into());
        let text = match line.char_indices().nth(180) {
            // A day alone needs only the usual preview. A word can match after the link.
            Some((end, _)) if !matching => {
                let preview = &line[..end];
                let wiki = preview.rsplit_once("[[");
                let wiki = wiki.filter(|(_, tail)| !tail.contains("]]"));
                let cut = wiki.or_else(|| {
                    preview.rsplit_once('[').filter(|(_, tail)| {
                        !tail.contains(')') && (tail.contains("](") || !tail.contains(']'))
                    })
                });
                format!("{}…", cut.map_or(preview, |(text, _)| text))
            }
            _ => line.to_owned(),
        };
        return Some(
            kit::markdown(key, text)
                .document(super::notes::document(root))
                .in_row()
                .fields()
                .full_width()
                .into_any_element(),
        );
    }
    Some(kit::text::one_line(Type::Body, colors().text, line.to_owned()).into_any_element())
}

fn control(link: kit::Link) -> gpui::Div {
    kit::link::in_row(div().min_w_0().child(link))
}

fn row_element(
    root: &SplatRoot,
    at: usize,
    previous: Option<usize>,
    (keys, row): (&kit::Keys<SplatRoot>, usize),
    marks: &Marks,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> kit::list::Item {
    let c = colors();
    let (book, page) = (&root.app.timeline, &root.app.timeline_page);
    let event = &book.events()[at];
    let (id, day) = (event.id.as_str(), event.kind == Kind::Day);
    let context = day
        || previous.is_none_or(|before| {
            book.shape().days[before] != book.shape().days[at]
                || book.events()[before].session != event.session
        });
    let session = session_label(root, event).or_else(|| {
        previous
            .filter(|&i| book.events()[i].session.is_some())
            .map(|_| "No session".to_owned())
    });
    let words = row_words(book, &page.plan_names.saved_runs, at, session, context);
    let selected = page.selected.as_deref() == Some(id);
    let (face, color, height) = match event.kind {
        Kind::Day => (Type::Section, c.text, Density::Read.row() + S),
        Kind::Encounter | Kind::Event => (Type::Strong, c.text, Density::Read.row()),
        _ => (Type::Body, c.muted, Density::Read.control()),
    };
    let icon = kit::icon(
        kind_icon(event.kind),
        Type::Name,
        if day { c.text } else { c.muted },
    );
    let title = kit::text::one_line(face, color, words.title.clone());
    let mut first = kit::h_flex().max_w_full().gap(S).child(title.min_w_0());
    let mut name = vec![words.title];
    if !day && event.own_title().is_some() {
        name.push(event.kind.word().into());
    }
    if super::copied(root, id) {
        first = first.child(kit::secondary_text(super::copy_words(true, event.kind)).flex_none());
    }
    if let Some(time) = book.shape().times[at].and_then(Moment::time) {
        name.push(time.clone());
        first = first.child(kit::secondary_text(time).flex_none());
    }
    if let Some(open) = words.open {
        name.push(open.clone());
        let key = ElementId::Name(format!("timeline-run-{id}").into());
        if let Some(run) = event.run {
            first = first.child(control(super::detail::live_log(run, key, open, cx)));
        }
    }
    // Each fact is whole. The first line is empty, so a fact with no room beside the title goes
    // below it, out of the clip.
    let mut facts = kit::wrapping_row()
        .h(Type::Small.line_px())
        .min_w_0()
        .flex_shrink(1000.)
        .overflow_hidden()
        .child(div().h_full());
    let warning = crate::design::colors().result.warning;
    let mut wrong = Vec::new();
    for (part, tint) in words.detail {
        name.push(part.clone());
        let color = crate::gui::theme::color(tint);
        let fact = kit::text::one_line(Type::Small, color, part);
        // What is wrong is always there, and a line of its own takes no room from the title.
        if tint == warning {
            wrong.push(fact.max_w_full());
        } else {
            facts = facts.child(fact.flex_none().pr(S));
        }
    }
    // The rows below stay in place while the DM types.
    let warned = event.time_not_read();
    match &root.pages.timeline.warned {
        Some((open, false)) if open == id && warned => drop(wrong.remove(0)),
        Some((open, true)) if open == id && !warned => {
            wrong.insert(0, div().h(Type::Small.line_px()));
        }
        _ => {}
    }
    first = first.child(facts);
    let place = event.place.trim();
    if !place.is_empty() {
        name.push(place.to_owned());
        let found = root
            .app
            .lookup
            .index()
            .and_then(|index| index.place_named(&place.to_lowercase()).map(|e| e.id));
        let place = if let Some(to) = found {
            let key = ElementId::Name(format!("timeline-place-{id}").into());
            control(
                super::detail::place_link(key, place.to_owned(), to, cx)
                    .small()
                    .wrap(),
            )
        } else {
            kit::secondary_text(place.to_owned())
        };
        // Keep the place together. If the title needs the line, let the place start the next.
        first = kit::wrapping_row()
            .max_w_full()
            .gap_x(S)
            .child(first)
            .child(place.flex_none().max_w_full());
    }
    let edges = root.pages.timeline.gaps.edges.clone();
    let body = kit::v_flex()
        .relative()
        .child(kit::on_prepaint(move |bounds, _, _| {
            edges.borrow_mut().insert(row, bounds.right());
        }))
        .min_w_0()
        .py(XS)
        .items_start()
        .child(first)
        .children(wrong)
        .children(preview(root, at, window))
        .children(marks.links(root, at, cx).into_iter().map(control));
    let key = ElementId::Name(format!("timeline-row-{id}").into());
    let element = kit::Row::new(key, name.join(" · "))
        .bind(keys, row, cx.weak_entity())
        .height(height)
        .grows()
        .selected(selected)
        .unsaved(book.event_marked(id))
        .child(icon)
        .child(body);
    let hover = ElementId::Name(format!("timeline-row-hover-{id}").into());
    let spine = div()
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(HAIRLINE_WIDTH)
        .bg(c.rule);
    let press = root.pages.timeline.gaps.press.clone();
    let place = div()
        .id(hover)
        .on_mouse_down(gpui::MouseButton::Left, move |event, _, _| {
            press.set(event.position)
        })
        .relative()
        .pl(MIN_TARGET + XS)
        .child(spine)
        .when(warned, |row| row.with_tooltip(crate::timeline::TIME_REPAIR));
    let order = book.shape();
    let place = kit::drag::in_place(
        place,
        Drag(id.to_owned()),
        cx.listener(move |root, _, _, cx| {
            root.pages.timeline.gaps.drag = Some(DragState::Pressed(order.clone()));
            cx.notify();
        }),
    );
    element.wrap(move |element| place.child(element))
}
