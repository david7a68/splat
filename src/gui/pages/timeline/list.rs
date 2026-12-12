//! The Timeline's list of events: one row for each event that
//! passes the filters, in story order, in a virtual list, so a long timeline costs a frame no more
//! than a short one. Each row has the spine and the kind's icon, the title (a day's in capitals),
//! and its second line in `Small` with each status part in its own colour; an open fight's result
//! is a link back to its run.
use crate::gui::kit::RowIds as _;
use crate::gui::theme::{HAIRLINE_WIDTH, PANEL_MIN_WIDTH, S, Type, TypeExt, TypeFace, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{RowTint, RowWords, long_rest_status, short_session};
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

/// The list, or `No matching events` when the filters hide every event.
pub(crate) fn render(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let view = root.app.timeline_page.view(&root.app.timeline);
    if view.rows.is_empty() {
        // An unreadable file has its own message, and no filter caused it.
        if root.app.timeline.unreadable().is_some() {
            return div().into_any_element();
        }
        return kit::empty_state(
            icons::TIMELINE,
            "No matching events",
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
        let key = kit::PlaceKey::new("timeline-list", root.app.campaigns.active_id())
            .view(root.app.timeline_page.list_filters());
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
    // The row before the target comes to the top, as the list opened before.
    if let Some(target) = root.app.timeline_page.scroll_to.take()
        && let Some(row) = view.rows.iter().position(|&index| index == target)
    {
        root.pages
            .timeline
            .list
            .scroll()
            .scroll_to_item(row.saturating_sub(1), ScrollStrategy::Top);
    }
    let clock = (width >= PANEL_MIN_WIDTH && view.now.is_some()).then(|| root.app.timeline.shape());
    let count = view.rows.len();
    let open = root.app.timeline_page.selected.clone();
    let page = root.pages.timeline.list.page(ROW + ROW_GAP, 10);
    let keys = kit::Keys::new(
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
    .rows(index, commands);
    let row_keys = keys.clone();
    keys.fill(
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
                    let words = root.app.timeline_page.row_words(
                        event,
                        view.days[index],
                        session.as_deref().map(short_session),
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
                        (&row_keys, row),
                        cx,
                    ))
                })
                .collect::<Vec<_>>()
        }),
        cx,
    )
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
    let (copied, removed) = (event.id.clone(), event.id.clone());
    vec![
        kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            "Copy link",
            move |root: &mut SplatRoot, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
                root.app.timeline_page.copied = Some((copied.clone(), std::time::Instant::now()));
                root.ctx.request_repaint_after(super::detail::COPIED_FOR);
                cx.notify();
            },
        ),
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Remove",
            move |root: &mut SplatRoot, _, cx| {
                let acts = crate::timeline::page::DetailActs {
                    removed: true,
                    ..crate::timeline::page::DetailActs::default()
                };
                super::detail::apply(root, &removed, acts, cx);
            },
        )
        .blocked(open_run.then_some("This run is open. Close it first."))
        .destructive(),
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
fn row_element(
    id: String,
    kind: Kind,
    start: Option<u64>,
    words: RowWords,
    (selected, unsaved): (bool, bool),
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
    let keys = keys.clone();
    let row = kit::Row::new(ElementId::Name(format!("timeline-row-{id}").into()), name)
        .listed(keys.listed())
        .height(ROW)
        .selected(selected)
        .unsaved(unsaved)
        .on_click(cx.listener(move |root, _, window, cx| keys.act(root, at, window, cx)))
        .child(icon)
        .children(clock.map(|time| {
            kit::secondary_text(time)
                .number_align()
                .flex_none()
                .w(S * 5.0)
        }))
        .child(text);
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
