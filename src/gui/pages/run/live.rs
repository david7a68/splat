//! The fight: the header, the roster with its messages, and the panel beside it. With Lookup or
//! Notes in the panel's place, the actions and the amount go below the roster.
use super::{Side, arrivals, dock, footer, header, on_run, panel, roster};
use crate::encounter_run::{FocusTarget, Panel, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};
use theme::{Density, Type, colors};

const OVERFLOW_LINE: f32 = 22.0;

pub(super) fn render(
    root: &mut SplatRoot,
    room: Pixels,
    reading: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(run) = root.app.encounters.run_mut() else {
        return div().into_any_element();
    };
    let reveal = std::mem::take(&mut run.page.scroll);
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let compact = run.page.hide_panel;
    let width = super::list_width(run, Side::Live, room, window, cx);
    let handle = root.pages.run.roster_scroll.clone();
    let focus = root
        .pages
        .run
        .roster_focus
        .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
        .clone();
    if run.page.focus == Some(FocusTarget::Roster) {
        window.focus(&focus, cx);
    }
    let order = run.state().order.clone();
    // The rows take their height from the window, so a message under them moves no row.
    let chrome = if compact { 330.0 } else { 220.0 };
    let guess = f32::from(window.viewport_size().height) - chrome;
    let plan = roster::Plan::new(run, &order, f32::from(width), guess, window);
    let total = plan.height * order.len() as f32;
    let drawn = f32::from(handle.bounds().size.height);
    let shown = if drawn > 1.0 { drawn } else { guess };
    let overflow = total > shown + 1.0;
    let view = if overflow {
        // Whole rows, so that the last page starts with one too.
        ((shown - OVERFLOW_LINE + 2.0) / plan.height).floor() * plan.height
    } else {
        shown
    };
    let resized = std::mem::replace(&mut root.pages.run.roster_room, shown) != shown;
    if reveal || resized {
        let place = |row| order.iter().position(|index| *index == row);
        if let Some(at) = place(run.key_row()) {
            // With the row after it, so the DM sees who comes next.
            let top = at as f32 * plan.height;
            let next = run.next_up().and_then(place) == Some(at + 1);
            let bottom = top + plan.height * if next { 2.0 } else { 1.0 };
            let now = -f32::from(handle.offset().y);
            // The first row in view starts at the view's top.
            let least = ((bottom - view) / plan.height).ceil() * plan.height;
            let wanted = now.max(least).min(top).clamp(0.0, (total - view).max(0.0));
            if (wanted - now).abs() > 0.5 {
                handle.set_offset(gpui::point(px(0.0), px(-wanted)));
            }
        }
    }
    let rows = plan.rows(root, run, &order, &handle, shown, true, window, cx);
    let overflow = overflow
        .then(|| overflow_line(run, &order, plan.height, view, &handle))
        .flatten();
    let rows = div()
        .when(overflow.is_some(), |rows| rows.pb(px(shown - view)))
        .child(rows);
    let messages = footer::notes("run-messages", run.notes(), cx);
    let list = arrivals::drop_zone(
        kit::v_flex().flex_1().min_h_0().track_focus(&focus),
        "run-roster-drop",
        cx,
    )
    .child(kit::scroll::scroll_column_with("run-roster", &handle, rows));
    let main = kit::v_flex()
        .relative()
        .h_full()
        .w(width)
        .flex_none()
        .child(header::live(run, &root.app.party.reader, width, window, cx))
        .child(plan.labels(order.len()))
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(
            kit::v_flex()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .children(overflow),
        )
        .children(notice(run, cx))
        .children(kit::panes::message_footer("run-roster", messages))
        .child(kit::layer::room_end())
        .when(compact, |page| {
            let id = "run-quick-dice".into();
            let dice = kit::menu::is_open(&id, window, cx).then(|| {
                let roller = div()
                    .w(width.min(px(420.0)))
                    .p(theme::S)
                    .child(dock::dice(run, cx));
                kit::menu::layer_for(&id, roller, window, cx)
            });
            page.child(kit::layer::room_start(px(0.0)))
                .children(dice)
                .child(panel::compact_actions(run, width, window, cx))
                .child(kit::layer::room_end())
                .child(dock::render(run, Panel::Reference, width, cx))
        });
    super::with_panel(root, Side::Live, main, (room, reading), window, cx)
}

/// What is out of view above and below, and what needs the DM there.
fn overflow_line(
    run: &Run,
    order: &[usize],
    height: f32,
    view: f32,
    handle: &gpui::ScrollHandle,
) -> Option<AnyElement> {
    let c = colors();
    let top = -f32::from(handle.offset().y);
    let hidden = |out: &dyn Fn(f32) -> bool| -> Vec<usize> {
        let rows = order.iter().enumerate();
        rows.filter(|(at, _)| out(*at as f32 * height))
            .map(|(_, index)| *index)
            .collect()
    };
    let above = hidden(&|start| start < top - 1.0);
    let below = hidden(&|start| start + height > top + view + 1.0);
    let words = run.overflow_words(&above, &below)?;
    Some(
        div()
            .id("run-roster-overflow")
            .absolute()
            .bottom_0()
            .flex()
            .items_center()
            .h(px(OVERFLOW_LINE))
            .w_full()
            .bg(c.page)
            .border_t(theme::HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .child(kit::text::one_line(Type::Small, c.muted, words))
            .into_any_element(),
    )
}

/// What sync or the run did by itself, with the Log.
fn notice(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let whole = run.notice.clone()?;
    let (tone, words) = match &run.notice_summary {
        Some(summary) => (kit::Tone::Warning, summary.clone()),
        None => (kit::Tone::Success, whole.clone()),
    };
    let log = kit::Button::quiet("run-live-notice-log", "Log")
        .density(Density::Read)
        .on_click(on_run(cx, |run| {
            run.page.show(Panel::Log);
            run.page.wants_side_closed = true;
        }));
    let dismiss = kit::IconButton::new("run-live-notice-dismiss", icons::CLOSE, "Dismiss")
        .on_click(on_run(cx, |run| {
            run.notice = None;
            run.notice_summary = None;
            run.page.return_to_side();
        }));
    let message = kit::Message::new(tone, words)
        .small()
        .whole("run-live-notice-words", whole)
        .action(log)
        .dismiss(dismiss);
    Some(
        div()
            .id("run-live-notice")
            .flex_none()
            .mt(theme::S)
            .child(message)
            .into_any_element(),
    )
}
