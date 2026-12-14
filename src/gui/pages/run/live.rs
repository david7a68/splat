//! A live roster, its notices and optional Log or Prep beside the selected card.
//! With Lookup or Notes in the side column, move the controls below the list.
use super::{Side, dock, footer, header, on_run, panel, roster};
use crate::encounter_run::{Panel, view};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px,
};
use theme::{Density, Type, colors};

/// The footer's height.
pub(super) const FOOTER_HEIGHT: f32 = 28.0 + 7.0;

#[cfg(test)]
thread_local! {
    /// How many roster rows the last frame built (a test of the virtual list).
    pub(super) static ROWS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Running phase.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let room = super::page_width(root, window, cx);
    let window_width = window.viewport_size().width;
    let height = window.viewport_size().height - theme::S * 2.0;
    let side = super::side_width(Side::Live, room, window_width, cx);
    let arrivals = super::arrivals_prepare(root);
    // A changed window size must not leave the selected row out of view.
    let scroll = root
        .app
        .encounters
        .run_mut()
        .is_some_and(|run| std::mem::take(&mut run.scroll_to_selected));
    // Docking Lookup or arming a roll can shrink the roster without resizing
    // the window. Reveal the selected row once the new bounds have landed.
    let actual = px(root.pages.run.roster_box.get());
    let resized = root.pages.run.roster_room.replace(actual) != Some(actual);
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let hide_panel = run.hide_panel;
    let roster_width = if hide_panel {
        (room - theme::M).min(px(theme::RUN_LARGE.max_width))
    } else {
        room - side - theme::M
    };
    // The roster's box as it was laid out last frame; before the first, an estimate.
    let measured = root.pages.run.roster_box.get();
    let roster_room = if measured > 1.0 {
        measured
    } else {
        f32::from(height)
            - (theme::RUN_REGULAR.hp * 1.6).max(36.0)
            - f32::from(Density::Scan.control())
            - 32.0
            - if hide_panel { view::DOCK_HEIGHT } else { 0.0 }
            - if hide_panel {
                crate::rolls::BAR_BUTTONS + 4.0
            } else {
                0.0
            }
    };
    let roster_box = root.pages.run.roster_box.clone();
    let roster_whole = root.pages.run.roster_whole.clone();
    let current = run.current();
    let next_up = run.next_up();
    let order = run.state.order.clone();
    let plan = roster::plan_cached(
        &mut root.pages.run.plan_cache,
        run,
        &order,
        f32::from(roster_width - theme::SCROLL_BAR_WIDTH),
        roster_room,
        roster::Spare::ToRows {
            lent: (root.pages.run.roster_whole.get() - roster_room).max(0.0),
        },
        window,
    );

    let handle = root.pages.run.roster_scroll.clone();
    let roster_focus = root
        .pages
        .run
        .roster_focus
        .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
        .clone();
    let spans = plan.spans(&order);
    let list_height = if plan.overflow {
        plan.room - view::OVERFLOW_LINE
    } else {
        plan.room
    };
    if (scroll || resized)
        && let Some(&(top, bottom, _)) = spans.iter().find(|(.., index)| *index == run.key_row())
    {
        // The next row too when it follows, so the DM sees who is coming; past a margin at
        // each end, so neither row is cut.
        let shown = f32::from(handle.bounds().size.height);
        let shown = if shown > 1.0 { shown } else { list_height };
        let bottom = next_up
            .and_then(|next| spans.iter().find(|(.., index)| *index == next))
            .filter(|(next_top, next_bottom, _)| {
                *next_top >= top && next_bottom - top + 8.0 < shown
            })
            .map_or(bottom, |(_, next_bottom, _)| *next_bottom);
        let offset = -f32::from(handle.offset().y);
        let wanted = if top - 4.0 < offset {
            (top - 4.0).max(0.0)
        } else if bottom + 4.0 > offset + shown {
            bottom + 4.0 - shown
        } else {
            offset
        };
        if (wanted - offset).abs() > 0.5 {
            handle.set_offset(gpui::point(px(0.0), px(-wanted)));
        }
    }
    // Only the rows in view (and a view's height each side) are built: a long roster costs a
    // frame what a short one does (`kit::placed_rows`).
    let places: Vec<(f32, f32)> = spans
        .iter()
        .map(|&(top, bottom, _)| (top, bottom))
        .collect();
    #[cfg(test)]
    ROWS_BUILT.set(0);
    let rows = kit::placed_rows(&places, &handle, list_height, |at| {
        #[cfg(test)]
        ROWS_BUILT.with(|built| built.set(built.get() + 1));
        let index = order[at];
        roster::row(
            root,
            run,
            index,
            roster::TurnMark::of(index, current, next_up),
            &plan,
            (at, roster::Use::Live),
            window,
            cx,
        )
    });
    // Only a list the plan cannot fit has the line: one drawn for a list that fits takes its
    // own height from the rows and then keeps itself (the rows no longer fit beside it).
    let overflow_line = plan
        .overflow
        .then(|| overflow_note(run, &handle, &spans, list_height))
        .flatten();
    let header_sheet = header::sheet_in_header(run, roster_width, window).is_some();
    let notice = live_notice(run, header_sheet, roster_width, window, cx);
    let messages = footer::messages(run, false, cx);
    let main =
        kit::v_flex()
            .relative()
            .h_full()
            .w(roster_width)
            .flex_none()
            .child(header::live(
                run,
                &root.app.party.reader,
                roster_width,
                window,
                cx,
            ))
            .child(roster::labels(&plan, order.len()))
            .child(
                kit::v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    // The rows' box with the notice and messages under it: what they take of it
                    // is lent to them (`Spare::ToRows`).
                    .child(
                        gpui::canvas(
                            move |bounds, window, _| {
                                let height = f32::from(bounds.size.height);
                                if (roster_whole.get() - height).abs() > 0.5 {
                                    roster_whole.set(height);
                                    crate::gui::kit::refresh_next_frame(window);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        // The rows' box: its height is the room the next frame fits them to.
                        kit::v_flex()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(
                                gpui::canvas(
                                    move |bounds, window, _| {
                                        let height = f32::from(bounds.size.height);
                                        if (roster_box.get() - height).abs() > 0.5 {
                                            roster_box.set(height);
                                            crate::gui::kit::refresh_next_frame(window);
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .child(
                                panel::group_drop_zone(
                                    kit::v_flex().flex_1().min_h_0().track_focus(&roster_focus),
                                    "run-roster-drop",
                                    cx,
                                )
                                .child(
                                    kit::scroll::scroll_column_with("run-roster", &handle, rows),
                                ),
                            )
                            .children(overflow_line),
                    )
                    .children(notice)
                    .when(!messages.is_empty(), |body| {
                        body.child(
                            kit::v_flex()
                                .flex_none()
                                .gap(theme::S)
                                .pt(theme::S)
                                .children(messages),
                        )
                    }),
            )
            .when(hide_panel, |page| {
                page.child(kit::layer::room_start(px(0.0)))
                    .child(panel::compact_actions(run, roster_width, window, cx))
                    .child(kit::layer::room_end())
            })
            .when(matches!(run.panel, Panel::Log | Panel::Encounter), |page| {
                let scroll =
                    root.pages
                        .run
                        .panel_scroll(&panel::body_id(run, run.panel, run.selected));
                let (title, body) = if run.panel == Panel::Log {
                    ("Combat log", panel::log(run, cx))
                } else {
                    ("Encounter prep", panel::prep(run, Some(&scroll), cx))
                };
                page.child(
                    kit::v_flex()
                        .flex_none()
                        .h(height * 0.32)
                        .child(kit::rule())
                        .child(
                            kit::h_flex()
                                .justify_between()
                                .child(kit::text(Type::Heading, colors().text, title))
                                .child(
                                    kit::IconButton::new(
                                        "run-close-reference",
                                        icons::CLOSE,
                                        "Close reference",
                                    )
                                    .on_click(on_run(cx, |run| run.panel = Panel::Reference)),
                                ),
                        )
                        .child(kit::scroll::scroll_column_with(
                            "run-reference",
                            &scroll,
                            body,
                        )),
                )
            })
            .when(hide_panel, |page| {
                page.child(dock::render(run, roster_width, cx))
                    .child(dock::dice(run, cx))
            })
            .when(run.ending, |page| page.child(footer::live(run, cx)));
    let mut page = kit::flex_row().size_full().child(main);
    if !hide_panel {
        let panel = panel::render(root, run, side, arrivals, window, cx);
        page = page.child(div().w(theme::M).flex_none()).child(
            super::side_column(Side::Live, room, window_width).render(room, panel, window, cx),
        );
    }
    page.into_any_element()
}

/// In a long roster, what is out of view, on which side, and what needs attention there
/// (`overflow_note`): a row cut by the edge counts as out of view.
fn overflow_note(
    run: &crate::encounter_run::Run,
    handle: &gpui::ScrollHandle,
    spans: &[(f32, f32, usize)],
    list_height: f32,
) -> Option<AnyElement> {
    let c = colors();
    let shown = f32::from(handle.bounds().size.height);
    let top = -f32::from(handle.offset().y);
    let bottom = top + if shown > 1.0 { shown } else { list_height };
    let above: Vec<usize> = spans
        .iter()
        .filter(|(start, ..)| *start < top - 1.0)
        .map(|(.., index)| *index)
        .collect();
    let below: Vec<usize> = spans
        .iter()
        .filter(|(_, end, _)| *end > bottom + 1.0)
        .map(|(.., index)| *index)
        .collect();
    let words = run.overflow_words(&above, &below)?;
    Some(
        div()
            .id("run-roster-overflow")
            .flex()
            .items_center()
            .flex_none()
            .h(px(view::OVERFLOW_LINE))
            .w_full()
            .bg(c.page)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .child(kit::text::one_line(Type::Small, c.muted, words))
            .into_any_element(),
    )
}

/// A notice under the roster that sync or the run left (the header shows a sheet's summary):
/// its words, `Log` and its close (`live_notice`).
fn live_notice(
    run: &crate::encounter_run::Run,
    header_sheet: bool,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let notice = run.notice.clone()?;
    if header_sheet {
        return None;
    }
    // A sheet's changes keep one line (FJ4): the first of their shorter forms that fits beside
    // the bar, icon, Log and Dismiss. The Log keeps the whole change.
    let room = width
        - theme::L * 6.0
        - theme::S
        - theme::MARK_WIDTH
        - super::measure::width(window, Type::Small, icons::WARN);
    let notice = match &run.notice_summary {
        Some(summary) => {
            let forms = crate::encounter_run::notice::roster_sheet_forms(summary);
            let fits =
                |form: &&String| super::measure::width(window, Type::Small, form.as_str()) <= room;
            match forms.iter().find(fits) {
                Some(form) => form.clone(),
                None => crate::design::words_that_fit_by(
                    forms.last().map_or(summary.as_str(), String::as_str),
                    f32::from(room),
                    |words| f32::from(super::measure::width(window, Type::Small, words)),
                ),
            }
        }
        None => notice.clone(),
    };
    // One form for every result: the tone marks the icon and bar (a sheet that changed warns;
    // an arrival's place is a success), the words keep text colour. `Log` stands `L` after the
    // words when it fits on their line, else under them (`kit::Message`); the close is at the
    // line's end.
    let tone = if run.notice_summary.is_some() {
        kit::Tone::Warning
    } else {
        kit::Tone::Success
    };
    let whole = run.notice.clone().unwrap_or_default();
    let message = kit::Message::new(tone, notice)
        .small()
        .whole("run-live-notice-words", whole)
        .action(
            kit::Button::quiet("run-live-notice-log", "Log")
                .plain()
                .density(Density::Read)
                .on_click(on_run(cx, |run| {
                    run.panel = Panel::Log;
                    run.close_lookup = true;
                })),
        )
        .dismiss(
            kit::IconButton::new("run-live-notice-dismiss", icons::CLOSE, "Dismiss").on_click(
                on_run(cx, |run| {
                    run.notice = None;
                    run.return_focus = run.lookup_open;
                }),
            ),
        );
    Some(
        div()
            .id("run-live-notice")
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .min_h(Density::Read.control())
            .mt(theme::S)
            .child(message)
            .into_any_element(),
    )
}
