//! The list of events: one row each, drawn only while it is on screen.
use super::pickers::session_words;
use crate::design::memo::{Memo, Revision};
use crate::gui::kit::list_place::Scroller as _;
use crate::gui::theme::{Density, HAIRLINE_WIDTH, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{matching_passage, row_words, short_session};
use crate::timeline::{Event, Kind, Moment, kind_icon};
use crate::trackers::ledger::NoticeRef;
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ListState, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};
use std::{
    collections::{HashMap, HashSet},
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
            kit::link(key, words)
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

fn view(root: &mut SplatRoot) -> Arc<Vec<usize>> {
    root.app.timeline_page.view(&root.app.timeline)
}

fn row_of(root: &mut SplatRoot, id: &str) -> Option<usize> {
    let at = root.app.timeline.position(id)?;
    view(root).binary_search(&at).ok()
}

pub(super) fn open_row(root: &mut SplatRoot) -> Option<usize> {
    let open = root.app.timeline_page.selected.clone()?;
    row_of(root, &open)
}

fn event_id(root: &mut SplatRoot, row: usize) -> Option<String> {
    let at = *view(root).get(row)?;
    Some(root.app.timeline.events().get(at)?.id.clone())
}

pub(super) fn keys(root: &mut SplatRoot) -> kit::Keys<SplatRoot> {
    let count = view(root).len();
    let (first, page) = root
        .pages
        .timeline
        .column
        .as_ref()
        .map_or((0, 10), |(_, list)| {
            let first = first_whole(list);
            let bottom = list.viewport_bounds().bottom();
            let shown = (first..count)
                .take_while(|&row| {
                    list.bounds_for_item(row)
                        .is_some_and(|b| b.bottom() <= bottom)
                })
                .count();
            (first, shown.max(1))
        });
    let open = open_row(root).filter(|row| (first..first + page).contains(row));
    let start = event_id(root, open.unwrap_or(first));
    kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.timeline.list,
        |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = event_id(root, row) {
                root.app.timeline_page.open_match(id, &root.app.timeline);
                cx.notify();
            }
        },
    )
    .start_at(start)
    .rows(index, commands)
}

fn index(root: &mut SplatRoot) -> std::rc::Rc<kit::RowIndex> {
    let view = view(root);
    let events = root.app.timeline.events();
    let id = |&at: &usize| Some(SharedString::from(events.get(at)?.id.clone()));
    let index = &mut root.pages.timeline.index;
    index.of(&view, |rows| rows.iter().map(id).collect())
}

pub(crate) fn render(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let rows = view(root);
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
        return kit::empty_state(
            icons::TIMELINE,
            crate::design::no_matches!(heading "events"),
            "Clear the search and filters to see the whole timeline.",
            Some(all),
        )
        .into_any_element();
    }
    let scroll = follow_place(root, &rows);
    let first = first_whole(&scroll);
    let width = scroll.viewport_bounds().size.width;
    let marks = Marks::of(root);
    let keys = keys(root);
    let row_keys = keys.clone();
    let entity = cx.entity();
    let draw = move |row: usize, _: &mut gpui::Window, app: &mut gpui::App| {
        entity.update(app, |root, cx| {
            let previous = (row != first && row > 0).then(|| rows[row - 1]);
            row_element(root, rows[row], previous, (&row_keys, row), &marks, cx)
        })
    };
    let list = keys.measured("timeline-list", "Events", root, &scroll, draw, cx);
    // GPUI clears height hints when it first learns the width or the width changes.
    let follow = kit::on_prepaint(move |_, window, _| {
        if scroll.viewport_bounds().size.width != width {
            scroll.with_uniform_item_height(Density::Read.row());
            kit::refresh_next_frame(window);
        } else if first_whole(&scroll) != first {
            kit::refresh_next_frame(window);
        }
    });
    div()
        .size_full()
        .child(list)
        .child(follow)
        .into_any_element()
}

fn first_whole(list: &ListState) -> usize {
    let top = list.logical_scroll_top();
    (top.item_ix + usize::from(top.offset_in_item > XS)).min(list.item_count().saturating_sub(1))
}

/// Keep the reader's place when the events or the filters change.
fn follow_place(root: &mut SplatRoot, rows: &Arc<Vec<usize>>) -> ListState {
    let filters = root.app.timeline_page.filters.clone();
    let campaign = root.app.campaigns.active_id();
    let key = kit::PlaceKey::new("timeline-list", campaign).view(&filters);
    let last = root.pages.timeline.last_list.take();
    if let Some((_, top)) = last.filter(|(old, _)| *old != filters) {
        root.pages.timeline.list.reset();
        let open = open_row(root).map(|row| rows[row]);
        let new = root.pages.lists.place(&key).is_none();
        if root.app.timeline_page.scroll_to.is_none() && (open.is_some() || new) {
            let near = rows.partition_point(|at| *at < top).min(rows.len() - 1);
            root.app.timeline_page.scroll_to = open.or(Some(rows[near]));
        }
    }
    let events = root.app.timeline.events();
    let column = &mut root.pages.timeline.column;
    column.take_if(|(kept, _)| !Arc::ptr_eq(kept, rows));
    let (_, scroll) = column.get_or_insert_with(|| {
        root.pages.lists.rebuilt(&key);
        (
            rows.clone(),
            ListState::new(rows.len(), gpui::ListAlignment::Top, px(0.)),
        )
    });
    root.pages.lists.keep(&key, scroll, rows.len(), |row| {
        Some(kit::RowKey::of(&events.get(*rows.get(row)?)?.id))
    });
    if let Some(target) = root.app.timeline_page.scroll_to.take()
        && let Ok(row) = rows.binary_search(&target)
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
    let row = row_of(root, id);
    let app = &mut root.app;
    app.timeline.remove(id, app.sessions.mentioning(id));
    if app.timeline_page.selected.as_deref() == Some(id) {
        app.timeline_page.select(None);
    }
    cx.notify();
    let rows = view(root);
    if rows.is_empty() {
        root.pages.timeline.list.reset();
        return;
    }
    if let Some(row) = row {
        let next = row.min(rows.len() - 1);
        if root
            .pages
            .timeline
            .column
            .as_ref()
            .is_some_and(|(_, list)| list.logical_scroll_top().item_ix == row)
        {
            root.app.timeline_page.scroll_to = Some(rows[next]);
        }
        keys(root).set_active(root, next);
    }
    super::focus_list(root, window, cx);
}

fn commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(row) = row_of(root, id) else {
        return Vec::new();
    };
    let rows = view(root);
    let (at, book) = (rows[row], &root.app.timeline);
    let (events, event) = (book.events(), &book.events()[at]);
    let open_run = event.run.is_some() && event.run == book.open_id();
    let move_one = |up: bool, action, words| {
        let next = if up { at.checked_sub(1) } else { Some(at + 1) };
        let next = next.filter(|next| *next < events.len());
        let hidden = next.is_some_and(|next| rows.binary_search(&next).is_err());
        let hidden = hidden.then_some("The next event is hidden. Clear the filters first.");
        let after = if up { at.checked_sub(2) } else { next };
        let after = after.map(|after| events[after].id.clone());
        let id = id.to_owned();
        kit::RowCommand::keyed(action, words, move |root: &mut SplatRoot, _, cx| {
            super::detail::place(root, &id, after.as_deref(), cx);
        })
        .blocked(kit::key_list::move_blocked(up, next.is_none()).or(hidden))
    };
    let (copied, removed) = (id.to_owned(), id.to_owned());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            super::copy_words(false, event.kind),
            move |root: &mut SplatRoot, window, cx| super::copy_event(root, &copied, window, cx),
        ),
        move_one(true, kit::RowAction::Earlier, "Move up"),
        move_one(false, kit::RowAction::Later, "Move down"),
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete event",
            move |root: &mut SplatRoot, window, cx| delete_event(root, &removed, window, cx),
        )
        .blocked(open_run.then_some("This fight is open. Close it first.")),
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

/// A search hit takes precedence over the opening line of an event.
fn preview(root: &SplatRoot, event: &Event) -> Option<AnyElement> {
    let search = root.app.timeline_page.filters.search.trim();
    let hit = matching_passage(event, &search.to_lowercase()).map(|(_, line)| line);
    let line = match hit.as_deref() {
        Some(hit) => hit,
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
    if line.contains("[[") {
        let key = ElementId::Name(format!("timeline-note-{}", event.id).into());
        let text = match line.char_indices().nth(180) {
            Some((end, _)) => {
                let preview = &line[..end];
                let cut = preview
                    .rsplit_once("[[")
                    .filter(|(_, tail)| !tail.contains("]]"));
                format!("{}…", cut.map_or(preview, |(text, _)| text))
            }
            None => line.to_owned(),
        };
        return Some(
            kit::markdown(key, text)
                .in_row()
                .fields()
                .full_width()
                .into_any_element(),
        );
    }
    Some(kit::text::one_line(Type::Body, colors().text, line.to_owned()).into_any_element())
}

fn control(link: kit::Link) -> gpui::Div {
    kit::row_control(div().min_w_0().child(link))
}

fn row_element(
    root: &SplatRoot,
    at: usize,
    previous: Option<usize>,
    (keys, row): (&kit::Keys<SplatRoot>, usize),
    marks: &Marks,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
    let mut first = kit::h_flex().w_full().gap(S).child(title.min_w_0());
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
    for (part, color) in words.detail {
        name.push(part.clone());
        first = first.child(
            kit::text::one_line(Type::Small, crate::gui::theme::color(color), part).min_w_0(),
        );
    }
    let place = event.place.trim();
    if !place.is_empty() {
        name.push(place.to_owned());
        let found = root
            .app
            .lookup
            .index()
            .and_then(|index| index.place_named(&place.to_lowercase()).map(|e| e.id));
        first = if let Some(to) = found {
            let key = ElementId::Name(format!("timeline-place-{id}").into());
            first.child(control(
                super::detail::place_link(key, place.to_owned(), to, cx)
                    .small()
                    .cut(),
            ))
        } else {
            first.child(kit::text::one_line(Type::Small, c.muted, place.to_owned()).min_w_0())
        };
    }
    let body = kit::v_flex()
        .flex_1()
        .min_w_0()
        .py(XS)
        .items_start()
        .child(first)
        .children(preview(root, event))
        .children(marks.links(root, at, cx).into_iter().map(control));
    let key = ElementId::Name(format!("timeline-row-{id}").into());
    let element = kit::Row::new(key, name.join(" · "))
        .bind(keys, row, cx.weak_entity())
        .height(height)
        .grows()
        .selected(selected)
        .unsaved(book.event_unsaved(id))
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
    div()
        .id(hover)
        .relative()
        .pl(S)
        .child(spine)
        .child(element)
        .when(event.time_not_read(), |row| {
            row.tooltip(kit::tooltip::tip(crate::timeline::TIME_REPAIR.into()))
        })
        .into_any_element()
}
