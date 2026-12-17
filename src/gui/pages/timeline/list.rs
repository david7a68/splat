//! The Timeline's list of events: one row for each event that
//! passes the filters, in story order, in a virtual list, so a long timeline costs a frame no more
//! than a short one. Each row has the spine and the kind's icon, the title (a day's in capitals),
//! and its second line in `Small` with each status part in its own colour; an open fight's result
//! is a link back to its run.
use crate::gui::kit::{RowIds as _, list_place::Scroller as _};
use crate::gui::theme::{HAIRLINE_WIDTH, PANEL_MIN_WIDTH, S, Type, TypeExt, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{RowTint, RowWords, SessionGroup, long_rest_status, short_session};
use crate::timeline::{Kind, kind_icon, time_of_day};
use gpui::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledText, TextRun, div,
    prelude::*, px,
};

/// A row's height, and the gap under it.
const ROW: gpui::Pixels = px(44.0);
const ROW_GAP: gpui::Pixels = px(6.0);
/// The row's icon column: the spine sits at its centre, `SPINE` from the row's left.
const ICON_COLUMN: gpui::Pixels = px(16.0);

/// A short ledger ends at its last row, so its messages stay with the ledger.
pub(super) fn height(rows: usize) -> Option<gpui::Pixels> {
    (rows != 0).then_some(kit::KeyList::height_for_rows(ROW + ROW_GAP, rows))
}

/// Keep the session in the page header when its first row has scrolled away.
/// Never change a row's own words just because it moved through the viewport.
pub(super) fn top_session(root: &mut SplatRoot) -> Option<String> {
    let view = root.app.timeline_page.view(&root.app.timeline);
    let row = root.pages.timeline.first_whole.get();
    let SessionGroup::Same(id) = view.session_group(root.app.timeline.events(), row) else {
        return None;
    };
    super::pickers::session_words(root, id)
        .map(|label| format!("At top · {}", short_session(&label)))
}

/// Search and the list start from the same visible row.
pub(super) fn keys(root: &mut SplatRoot) -> kit::Keys<SplatRoot> {
    let view = root.app.timeline_page.view(&root.app.timeline);
    let list = &root.pages.timeline.list;
    let count = view.rows.len();
    let page = list.page(ROW + ROW_GAP, 10);
    let first = list.scroll().top(Some(count)).map_or(0, |(row, _)| row);
    let start = root
        .app
        .timeline_page
        .selected
        .as_ref()
        .and_then(|id| root.app.timeline.position(id))
        .and_then(|at| view.rows.binary_search(&at).ok())
        .filter(|row| (first..first + page).contains(row))
        .unwrap_or(first);
    let open = event_id(root, start);
    kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.timeline.list,
        |root: &mut SplatRoot, row, _, cx| {
            if let Some(id) = event_id(root, row) {
                open_event(root, id);
                cx.notify();
            }
        },
    )
    .start_at(open)
    .rows(index, commands)
}

/// The list, or `No events match` when the filters hide every event.
pub(crate) fn render(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let view = root.app.timeline_page.view(&root.app.timeline);
    let state = &mut root.pages.timeline;
    let filters = root.app.timeline_page.list_filters().clone();
    let key = kit::PlaceKey::new("timeline-list", root.app.campaigns.active_id()).view(&filters);
    if let Some((previous, rows)) = &state.last_list
        && previous != &filters
    {
        let top = state
            .list
            .scroll()
            .top(Some(rows.rows.len()))
            .and_then(|(row, _)| rows.rows.get(row))
            .copied();
        state.list.reset();
        let selected = root
            .app
            .timeline_page
            .selected
            .as_ref()
            .and_then(|id| root.app.timeline.position(id))
            .filter(|at| view.rows.binary_search(at).is_ok());
        // A matching open event leads. Otherwise return to this view's saved
        // row and offset. Only a new view needs the nearest event.
        if root.app.timeline_page.scroll_to.is_none()
            && (selected.is_some() || root.pages.lists.place(&key).is_none())
        {
            root.app.timeline_page.scroll_to = selected
                .or_else(|| {
                    top.and_then(|at| {
                        let row = view.rows.partition_point(|index| *index < at);
                        [row.checked_sub(1), Some(row)]
                            .into_iter()
                            .flatten()
                            .filter_map(|index| view.rows.get(index))
                            .min_by_key(|index| index.abs_diff(at))
                            .copied()
                    })
                })
                .or_else(|| view.rows.last().copied());
        }
    }
    state.last_list = Some((filters, view.clone()));
    if view.rows.is_empty() {
        // An unreadable file has its own message, and no filter caused it.
        if root.app.timeline.unreadable().is_some() {
            return div().into_any_element();
        }
        return kit::empty_state(
            icons::TIMELINE,
            crate::design::no_matches!(heading "events"),
            "Clear the search and filters to see the whole timeline.",
            Some(
                kit::Link::new("timeline-show-all", "Show all events").on_click(kit::clicked(
                    cx,
                    |root| {
                        root.app.timeline_page.show_all();
                    },
                )),
            ),
        )
        .into_any_element();
    }
    // The list's place in the window, by the event at its top; then the page's own move.
    {
        let events = root.app.timeline.events();
        root.pages.lists.keep(
            &key,
            root.pages.timeline.list.scroll(),
            view.rows.len(),
            |row| {
                let event = events.get(*view.rows.get(row)?)?;
                Some(kit::RowKey::of(&event.id))
            },
        );
    }
    // Reveal the event itself. Its neighbour can already be visible when a new
    // event lies just below the list. Keep one preceding row for context.
    if let Some(target) = root.app.timeline_page.scroll_to.take()
        && let Ok(row) = view.rows.binary_search(&target)
    {
        root.pages
            .timeline
            .list
            .scroll()
            .scroll_to_item_with_offset(row, ScrollStrategy::Top, 1);
    }
    let clock = (width >= PANEL_MIN_WIDTH && view.now.is_some()).then(|| root.app.timeline.shape());
    let keys = keys(root);
    let row_keys = keys.clone();
    let list = keys.fill(
        "timeline-list",
        "Events",
        root,
        cx.processor(move |root, range: std::ops::Range<usize>, _window, cx| {
            let view = root.app.timeline_page.view(&root.app.timeline);
            range
                .filter_map(|row| {
                    let index = *view.rows.get(row)?;
                    let event = root.app.timeline.events().get(index)?;
                    let session = event
                        .own_session()
                        .and_then(|id| super::pickers::session_words(root, id));
                    let session = if let Some(later) = event.sessions().nth(1).flatten() {
                        let last = root
                            .app
                            .timeline_page
                            .list_filters()
                            .session
                            .and_then(crate::timeline::page::Session::id)
                            .filter(|id| Some(*id) != event.own_session() && event.is_in(Some(*id)))
                            .unwrap_or(later);
                        let next = super::pickers::session_words(root, last);
                        Some(format!(
                            "Started in {} · Continued in {}",
                            session
                                .as_deref()
                                .map(short_session)
                                .unwrap_or("No session"),
                            next.as_deref()
                                .map(short_session)
                                .unwrap_or("a missing session")
                        ))
                    } else {
                        session.as_deref().map(short_session).map(str::to_owned)
                    };
                    let group = view.session_group(root.app.timeline.events(), row);
                    let words = root.app.timeline_page.row_words(
                        event,
                        view.days[index],
                        group.label(session.as_deref()),
                        view.flagged.get(&event.id).copied(),
                        root.app.timeline_page.road(&event.id),
                    );
                    let selected =
                        root.app.timeline_page.selected.as_deref() == Some(event.id.as_str());
                    // The one answer the event's title and save word read too (issue #1155).
                    let unsaved = root.app.timeline.event_unsaved(&event.id);
                    Some(row_element(
                        event.id.clone(),
                        event.kind,
                        clock.as_ref().and_then(|shape| shape.starts()[index]),
                        words,
                        (selected, unsaved),
                        preview(
                            &event.notes,
                            root.app.timeline_page.note_hit(index, &event.notes),
                            width >= px(600.),
                        ),
                        !selected && super::copied(root, &event.id),
                        (&row_keys, row),
                        cx,
                    ))
                })
                .collect::<Vec<_>>()
        }),
        cx,
    );
    let first = root.pages.timeline.first_whole.clone();
    let scroll = root.pages.timeline.list.scroll().clone();
    let count = view.rows.len();
    div()
        .relative()
        .size_full()
        .child(list)
        .child(kit::on_prepaint(move |_, window, _| {
            let row = scroll
                .top(Some(count))
                .map_or(0, |(row, cut)| row + usize::from(cut > 0.));
            if first.replace(row) != row {
                window.refresh();
            }
        }))
        .into_any_element()
}

/// Keep a note hit in view even if the list has no room for ordinary previews.
fn preview(notes: &str, hit: Option<&str>, wide: bool) -> Option<String> {
    let line = match hit {
        Some(passage) => passage,
        None if wide => notes.lines().next()?.trim(),
        None => return None,
    };
    let line = line
        .split_once(' ')
        .and_then(|(marker, words)| {
            (matches!(marker, "-" | "*" | "+")
                || (marker.len() <= 6 && marker.bytes().all(|byte| byte == b'#'))
                || marker.strip_suffix(['.', ')']).is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
                }))
            .then_some(words.trim_start())
        })
        .unwrap_or(line);
    Some(crate::sessions::plain_links(line))
}

/// The id of the event on row `row` of the list.
fn event_id(root: &mut SplatRoot, row: usize) -> Option<String> {
    let view = root.app.timeline_page.view(&root.app.timeline);
    let index = *view.rows.get(row)?;
    Some(root.app.timeline.events().get(index)?.id.clone())
}

/// The list's rows by their events, for the list as the filters show it now: built again only
/// when that view is built again (a change to the timeline or its filters).
fn index(root: &mut SplatRoot) -> std::rc::Rc<kit::RowIndex> {
    let view = root.app.timeline_page.view(&root.app.timeline);
    let events = root.app.timeline.events();
    root.pages.timeline.index.of(&view, |view| {
        view.rows
            .iter()
            .map(|&at| {
                events
                    .get(at)
                    .map(|event| SharedString::from(event.id.clone()))
            })
            .collect()
    })
}

/// Open the event `id`, as a press on its row does.
fn open_event(root: &mut SplatRoot, id: String) {
    let page = &mut root.app.timeline_page;
    page.select(Some(id));
    page.focus_title = false;
}

/// A row menu keeps the event it showed when it opened. The detail menu follows
/// the open event even when filters hide it. Only a visible row leaves a gap.
pub(super) fn delete_event(
    root: &mut SplatRoot,
    owner: &crate::timeline::OfEvent,
    from_row: Option<&crate::timeline::Event>,
    window: &mut gpui::Window,
    cx: &mut Context<SplatRoot>,
) {
    let book = &root.app.timeline;
    let page = &mut root.app.timeline_page;
    let Some(at) = book.position(&owner.id) else {
        return;
    };
    let event = &book.events()[at];
    if book.file() != owner.file || (event.run.is_some() && event.run == page.open_run) {
        return;
    }
    let row = page.view(book).rows.binary_search(&at).ok();
    match from_row {
        Some(shown) if shown != event || row.is_none() => return,
        None if page.selected.as_deref() != Some(owner.id.as_str()) => return,
        _ => {}
    }
    super::detail::apply(
        root,
        &owner.id,
        crate::timeline::page::DetailAct::Remove,
        cx,
    );
    let count = root.app.timeline_page.view(&root.app.timeline).rows.len();
    if count == 0 {
        root.pages.timeline.list.reset();
        return;
    }
    if let Some(row) = row {
        keys(root).set_active(root, row.min(count - 1));
    }
    let focus = root.pages.timeline.list.focus_handle(cx, true);
    window.focus(&focus, cx);
}

/// What event `id` offers from its row's keys and its menu: the open event's Copy link and
/// Remove, for any row. Nothing when the event is gone or the filters hide it.
fn commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    let Some(row) = index(root).row_of(id) else {
        return Vec::new();
    };
    let view = root.app.timeline_page.view(&root.app.timeline);
    let Some(&index) = view.rows.get(row) else {
        return Vec::new();
    };
    let Some(event) = root
        .app
        .timeline
        .events()
        .get(index)
        .filter(|event| event.id == id)
    else {
        return Vec::new();
    };
    let link = crate::timeline::reference(event, view.days[index]);
    let open_run = event.run.is_some() && event.run == root.app.timeline_page.open_run;
    let removed = root.app.timeline.of_event(id);
    let copied = removed.clone();
    let shown = event.clone();
    let move_one = |up: bool| {
        let id = id.to_owned();
        let adjacent = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1)
        };
        let blocked = kit::key_list::move_blocked(
            up,
            adjacent.is_none_or(|at| at >= root.app.timeline.events().len()),
        );
        kit::RowCommand::keyed(
            if up {
                kit::RowAction::Earlier
            } else {
                kit::RowAction::Later
            },
            if up { "Move up" } else { "Move down" },
            move |root: &mut SplatRoot, _, cx| {
                use crate::timeline::{Place, page::DetailAct};
                let book = &root.app.timeline;
                let Some(at) = book.position(&id) else { return };
                let visible = root.app.timeline_page.view(book);
                if at != index || visible.rows.binary_search(&at).is_err() {
                    return;
                }
                if adjacent.is_some_and(|to| visible.rows.binary_search(&to).is_err()) {
                    root.pages.timeline.hidden_move = Some(super::HiddenMove {
                        id: id.clone(),
                        revision: book.revision(),
                        filters: root.app.timeline_page.list_filters().clone(),
                    });
                    cx.notify();
                    return;
                }
                root.pages.timeline.hidden_move = None;
                let place = if up && at == 1 {
                    Place::Start
                } else {
                    let target = if up {
                        at.checked_sub(2)
                    } else {
                        at.checked_add(1)
                    };
                    let Some(after) = target.and_then(|at| book.events().get(at)) else {
                        return;
                    };
                    Place::After(after.id.clone())
                };
                super::detail::apply(root, &id, DetailAct::Place(place), cx);
            },
        )
        .blocked(blocked)
    };
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            super::copy_label(event.kind),
            move |root: &mut SplatRoot, window, cx| {
                super::copy_link(root, &copied, &link, window, cx);
            },
        ),
        move_one(true),
        move_one(false),
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete event",
            move |root: &mut SplatRoot, window, cx| {
                delete_event(root, &removed, Some(&shown), window, cx);
            },
        )
        .blocked(open_run.then_some("This fight is open. Close it first.")),
    ]
}

/// The second line's words from byte `from`, muted, with each status part in its own colour.
fn second_line(words: &RowWords, from: usize) -> StyledText {
    let c = colors();
    let detail = words.detail.replace(['\n', '\r'], " ");
    let mut runs = Vec::new();
    let mut at = from.min(detail.len());
    let run = |len: usize, color: Hsla| TextRun {
        len,
        font: Type::Small.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    for (range, tint) in &words.spans {
        let (start, end) = (
            range.start.max(at).min(detail.len()),
            range.end.min(detail.len()),
        );
        if start >= end {
            continue;
        }
        if start > at {
            runs.push(run(start - at, c.muted));
        }
        let color = match tint {
            RowTint::Warning => c.result.warning,
            RowTint::Ruling(restores) => {
                crate::gui::theme::color(long_rest_status(*restores).color)
            }
        };
        runs.push(run(end - start, color));
        at = end;
    }
    if detail.len() > at {
        runs.push(run(detail.len() - at, c.muted));
    }
    StyledText::new(SharedString::from(
        detail[from.min(detail.len())..].to_owned(),
    ))
    .with_runs(runs)
}

/// One row: the spine and its kind's icon, the title (and a day heading's flag), the second
/// line; a press opens the event.
#[allow(clippy::too_many_arguments)]
fn row_element(
    id: String,
    kind: Kind,
    start: Option<u64>,
    words: RowWords,
    (selected, unsaved): (bool, bool),
    preview: Option<String>,
    copied: bool,
    (keys, at): (&kit::Keys<SplatRoot>, usize),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let day = kind == Kind::Day;
    let spine = |grow: bool| {
        div()
            .w(HAIRLINE_WIDTH)
            .when(grow, |line| line.flex_1())
            .when(!day, |line| line.bg(c.rule))
    };
    let icon = kit::v_flex()
        .items_center()
        .w(ICON_COLUMN)
        .h_full()
        .flex_none()
        .child(spine(true))
        .child(kit::icon(
            kind_icon(kind),
            Type::Name,
            if day { c.text } else { c.muted },
        ))
        .child(spine(true));
    let title = if day {
        kit::label(words.title.clone(), 0)
    } else {
        div().child(kit::text::one_line(
            if selected { Type::Strong } else { Type::Body },
            c.text,
            words.title.clone(),
        ))
    };
    let mut first = kit::h_flex().gap(S).min_w_0().child(title.min_w_0());
    if let Some(flag) = &words.flag {
        first = first.child(
            kit::flex_row()
                .flex_none()
                .gap(XS)
                .child(kit::icon(icons::WARN, Type::Small, c.result.warning))
                .child(kit::secondary_text(flag.clone())),
        );
    }
    if copied {
        first = first.child(kit::secondary_text(super::copy_done(kind)).flex_none());
    }
    let mut text = kit::v_flex().flex_1().min_w_0().child(first);
    if !words.detail.is_empty() {
        if words.open && !words.summary.is_empty() {
            // The open fight's result is a link back to its run; the words around it stay.
            let (before, _) = words.detail.split_once(&words.summary).unwrap_or(("", ""));
            let from = before.len() + words.summary.len();
            text = text.child(
                kit::h_flex()
                    .min_w_0()
                    .ty(Type::Small)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(kit::secondary_text(before.to_owned()))
                    .child(
                        kit::status_link(
                            ElementId::Name(format!("timeline-run-{id}").into()),
                            kit::Status::new(icons::RUN, words.summary.clone(), c.text),
                        )
                        .on_click(kit::clicked(cx, |root| {
                            root.app.timeline_page.wants_back_to_run = true;
                        })),
                    )
                    .child(second_line(&words, from)),
            );
        } else {
            text = text.child(
                div()
                    .ty(Type::Small)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(second_line(&words, 0)),
            );
        }
    }
    let clock = start.filter(|_| !day).map(time_of_day);
    let name = match &clock {
        Some(time) => format!("{} · {time}", words.name),
        None => words.name,
    };
    let row = kit::Row::new(ElementId::Name(format!("timeline-row-{id}").into()), name)
        .bind(keys, at, cx.weak_entity())
        .height(ROW)
        .selected(selected)
        .unsaved(unsaved)
        .child(icon)
        .children(clock.map(|time| {
            kit::secondary_text(time)
                .number_align()
                .flex_none()
                .w(S * 5.0)
        }))
        .child(text)
        .children(preview.filter(|line| !line.is_empty()).map(|line| {
            div()
                .flex_1()
                .min_w_0()
                .child(kit::text::one_line(Type::Small, c.muted, line))
        }));
    let row = div().h(ROW + ROW_GAP).pb(ROW_GAP).child(row);
    // A length the clock cannot count says why on hover, and how to write one.
    if words.warning {
        row.id(ElementId::Name(format!("timeline-row-hover-{id}").into()))
            .tooltip(kit::tooltip::tip(
                format!(
                    "{}. {}",
                    crate::timeline::TIME_NOT_COUNTED,
                    crate::timeline::TIME_REPAIR
                )
                .into(),
            ))
            .into_any_element()
    } else {
        row.into_any_element()
    }
}
