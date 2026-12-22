//! The fight: the header, the roster with its messages, and the panel beside it. With Lookup or
//! Notes in the panel's place, the actions and the amount go below the roster.
use super::{Side, arrivals, dock, footer, header, panel, roster};
use crate::encounter_run::{FocusTarget, Panel};
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};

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
    let chrome = if compact { 330.0 } else { 220.0 };
    let guess = f32::from(window.viewport_size().height) - chrome;
    let plan = roster::Plan::new(run, &order, f32::from(width), guess, window);
    let total = plan.height * order.len() as f32;
    let drawn = f32::from(handle.bounds().size.height);
    let shown = if drawn > 1.0 { drawn } else { guess };
    let resized = std::mem::replace(&mut root.pages.run.roster_room, shown) != shown;
    if reveal || resized {
        let place = |row| order.iter().position(|index| *index == row);
        if let Some(at) = place(run.key_row()) {
            let top = at as f32 * plan.height;
            let next = run.next_up().and_then(place) == Some(at + 1);
            let bottom = top + plan.height * if next { 2.0 } else { 1.0 };
            let now = -f32::from(handle.offset().y);
            let least = ((bottom - shown) / plan.height).ceil() * plan.height;
            let wanted = now.max(least).min(top).clamp(0.0, (total - shown).max(0.0));
            if (wanted - now).abs() > 0.5 {
                handle.set_offset(gpui::point(px(0.0), px(-wanted)));
            }
        }
    }
    let rows = plan.rows(root, run, &order, &handle, shown, true, window, cx);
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
        .child(list)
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
