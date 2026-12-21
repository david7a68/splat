//! The list of events: one row each, drawn only while it is on screen.
use super::pickers::session_words;
use crate::gui::kit::list_place::Scroller as _;
use crate::gui::theme::{HAIRLINE_WIDTH, PANEL_MIN_WIDTH, S, Type, TypeExt, TypeFace, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{
    RowTint, long_rest_status, matching_passage, row_words, short_session,
};
use crate::timeline::{Event, Kind, Place, kind_icon, time_of_day};
use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, Pixels, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, StyledText, TextRun, div, prelude::*, px,
};
use std::{ops::Range, sync::Arc};

const ROW: Pixels = px(44.0);
const ROW_GAP: Pixels = px(6.0);
/// The room a row needs to show its notes beside its facts.
const NOTES_FROM: Pixels = px(600.);

fn view(root: &mut SplatRoot) -> Arc<Vec<usize>> {
    root.app.timeline_page.view(&root.app.timeline)
}

/// The row of an event, while the filters show it.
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
    let list = &root.pages.timeline.list;
    let page = list.page(ROW + ROW_GAP, 10);
    let first = list.scroll().top(Some(count)).map_or(0, |(row, _)| row);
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

/// The id of each row, for the keys of the list.
fn index(root: &mut SplatRoot) -> std::rc::Rc<kit::RowIndex> {
    let view = view(root);
    let events = root.app.timeline.events();
    let id = |&at: &usize| Some(SharedString::from(events.get(at)?.id.clone()));
    let index = &mut root.pages.timeline.index;
    index.of(&view, |rows| rows.iter().map(id).collect())
}

pub(crate) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let rows = view(root);
    if rows.is_empty() {
        root.pages.timeline.last_list = None;
        if root.app.timeline.unreadable().is_some() {
            return div().into_any_element();
        }
        let all = kit::Link::new("timeline-show-all", "Show all events").on_click(kit::clicked(
            cx,
            |root| {
                let page = &mut root.app.timeline_page;
                page.edit_filters(|filters| *filters = Default::default());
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
    follow_place(root, &rows);
    let clock = width >= PANEL_MIN_WIDTH;
    let keys = keys(root);
    let row_keys = keys.clone();
    let draw = move |root: &mut SplatRoot, range: Range<usize>, _: &mut _, cx: &mut Context<_>| {
        let rows = view(root);
        let row = |row| {
            Some(row_element(
                root,
                *rows.get(row)?,
                (&row_keys, row),
                clock,
                width,
                cx,
            ))
        };
        range.filter_map(row).collect::<Vec<_>>()
    };
    let list = keys.fill("timeline-list", "Events", root, cx.processor(draw), cx);
    div().size_full().child(list).into_any_element()
}

/// Keep the reader's place when the events or the filters change.
fn follow_place(root: &mut SplatRoot, rows: &[usize]) {
    let filters = root.app.timeline_page.filters().clone();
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
    let scroll = root.pages.timeline.list.scroll();
    root.pages.lists.keep(&key, scroll, rows.len(), |row| {
        Some(kit::RowKey::of(&events.get(*rows.get(row)?)?.id))
    });
    if let Some(target) = root.app.timeline_page.scroll_to.take()
        && let Ok(row) = rows.binary_search(&target)
    {
        scroll.scroll_to_item_with_offset(row, ScrollStrategy::Top, 1);
    }
    let top = scroll.top(Some(rows.len())).map_or(0, |(row, _)| row);
    let top = rows[top.min(rows.len() - 1)];
    root.pages.timeline.last_list = Some((filters, top));
}

pub(super) fn delete_event(
    root: &mut SplatRoot,
    id: &str,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) {
    let row = row_of(root, id);
    let app = &mut root.app;
    let notes = app.sessions.mentioning(id).iter();
    let notes: Vec<_> = notes.map(|(_, label)| label.clone()).collect();
    app.timeline.remove(id, &notes);
    if app.timeline_page.selected.as_deref() == Some(id) {
        app.timeline_page.select(None);
    }
    cx.notify();
    let count = view(root).len();
    if count == 0 {
        root.pages.timeline.list.reset();
        return;
    }
    if let Some(row) = row {
        keys(root).set_active(root, row.min(count - 1));
    }
    super::focus_list(root, window, cx);
}

/// The acts on a row, in its menu and on its keys.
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
        let place = after.map_or(Place::Start, |after| Place::After(events[after].id.clone()));
        let id = id.to_owned();
        kit::RowCommand::keyed(action, words, move |root: &mut SplatRoot, _, cx| {
            super::detail::place(root, &id, &place, cx);
        })
        .blocked(kit::key_list::move_blocked(up, next.is_none()).or(hidden))
    };
    let (copied, removed) = (id.to_owned(), id.to_owned());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            super::copy_label(event.kind),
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
    let first = event.own_session().and_then(name);
    let Some(last) = event.sessions().skip(1).flatten().last() else {
        return first;
    };
    Some(format!(
        "Started in {} · Continued in {}",
        first.as_deref().unwrap_or("No session"),
        name(last).as_deref().unwrap_or("a missing session")
    ))
}

/// The line of the notes to show: the one that the search found, else the first if there is
/// room.
fn preview(root: &SplatRoot, event: &Event, wide: bool) -> Option<String> {
    let search = root.app.timeline_page.filters().search.trim();
    let hit = matching_passage(event, &search.to_lowercase()).map(|(_, line)| line);
    let first = || event.notes.lines().next().map(str::to_owned);
    let line = hit.or_else(|| first().filter(|_| wide))?;
    let marks = |c: char| matches!(c, '-' | '*' | '+' | '#') || c.is_whitespace();
    let line = crate::sessions::plain_links(line.trim_start_matches(marks));
    (!line.is_empty()).then_some(line)
}

fn row_element(
    root: &SplatRoot,
    at: usize,
    (keys, row): (&kit::Keys<SplatRoot>, usize),
    clock: bool,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (book, page) = (&root.app.timeline, &root.app.timeline_page);
    let event = &book.events()[at];
    let (id, day) = (event.id.as_str(), event.kind == Kind::Day);
    let session = session_label(root, event);
    let words = row_words(book, &page.plan_names.saved_runs, at, session);
    let selected = page.selected.as_deref() == Some(id);
    let start = book.shape().starts()[at].filter(|_| !day && clock);
    let time = start.map(time_of_day);
    let spine = |line: gpui::Div| line.w(HAIRLINE_WIDTH).when(!day, |line| line.bg(c.rule));
    let icon_color = if day { c.text } else { c.muted };
    let icon = kit::v_flex()
        .items_center()
        .w(px(16.0))
        .h_full()
        .flex_none()
        .child(spine(div().flex_1()))
        .child(kit::icon(kind_icon(event.kind), Type::Name, icon_color))
        .child(spine(div().flex_1()));
    let title = if day {
        kit::label(words.title.clone(), 0)
    } else {
        let face = if selected { Type::Strong } else { Type::Body };
        div().child(kit::text::one_line(face, c.text, words.title.clone()))
    };
    let mut first = kit::h_flex().gap(S).min_w_0().child(title.min_w_0());
    if super::copied(root, id) {
        first = first.child(kit::secondary_text(super::copy_done(event.kind)).flex_none());
    }
    let mut second = kit::h_flex()
        .gap(S)
        .min_w_0()
        .ty(Type::Small)
        .whitespace_nowrap()
        .overflow_hidden();
    let mut name = vec![words.title];
    if let Some(open) = words.open {
        name.push(open.clone());
        let key = ElementId::Name(format!("timeline-run-{id}").into());
        let link = kit::status_link(key, kit::Status::new(icons::RUN, open, c.text));
        second = second.child(link.on_click(kit::clicked(cx, |root| {
            root.app.timeline_page.wants_back_to_run = true;
        })));
    }
    let mut runs = Vec::new();
    for (at, (part, tint)) in words.detail.iter().enumerate() {
        let color = match tint {
            RowTint::Muted => c.muted,
            RowTint::Warning => c.result.warning,
            RowTint::Ruling(full) => crate::gui::theme::color(long_rest_status(*full).color),
        };
        let last = at + 1 == words.detail.len();
        runs.push(TextRun {
            len: part.len() + if last { 0 } else { " · ".len() },
            font: Type::Small.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    let warned = words
        .detail
        .iter()
        .any(|(_, tint)| *tint == RowTint::Warning);
    let detail: Vec<_> = words.detail.into_iter().map(|(part, _)| part).collect();
    let detail = detail.join(" · ").replace(['\n', '\r'], " ");
    if !detail.is_empty() {
        name.push(detail.clone());
        let text = StyledText::new(detail).with_runs(runs);
        second = second.child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(text),
        );
    }
    name.extend(time.clone());
    let time = time.map(|time| {
        kit::secondary_text(time)
            .number_align()
            .flex_none()
            .w(S * 5.0)
    });
    let key = ElementId::Name(format!("timeline-row-{id}").into());
    let element = kit::Row::new(key, name.join(" · "))
        .bind(keys, row, cx.weak_entity())
        .height(ROW)
        .selected(selected)
        .unsaved(book.event_unsaved(id))
        .child(icon)
        .children(time)
        .child(kit::v_flex().flex_1().min_w_0().child(first).child(second))
        .children(preview(root, event, width >= NOTES_FROM).map(|line| {
            let line = kit::text::one_line(Type::Small, c.muted, line);
            div().flex_1().min_w_0().child(line)
        }));
    let hover = ElementId::Name(format!("timeline-row-hover-{id}").into());
    let element = div().id(hover).h(ROW + ROW_GAP).pb(ROW_GAP).child(element);
    element
        .when(warned && event.time_not_read(), |row| {
            row.tooltip(kit::tooltip::tip(crate::timeline::TIME_REPAIR.into()))
        })
        .into_any_element()
}
