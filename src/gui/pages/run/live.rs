//! The fight: the header, the roster with its messages, and the panel beside it. Lookup or Notes
//! in the panel's place has the head of the panel above it, with Amount where it was.
use super::{Side, arrivals, dock, footer, header, panel, roster};
use crate::encounter_run::{FocusTarget, Panel};
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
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
    let order = run.state().listed();
    // A message under the list is in this number, so it moves no row.
    let guess = f32::from(window.viewport_size().height) - 172.0;
    let line = f32::from(width - theme::SCROLL_BAR_WIDTH);
    let plan = roster::Plan::new(run, &order, line, guess, window);
    let total = plan.height * order.len() as f32;
    let drawn = f32::from(handle.bounds().size.height);
    let shown = if drawn > 1.0 { drawn } else { guess };
    let resized = std::mem::replace(&mut root.pages.run.roster_room, shown) != shown;
    if reveal || resized {
        let place = |row| order.iter().position(|index| *index == row);
        if let Some(at) = place(run.key_row()) {
            let top = at as f32 * plan.height;
            let next = run.next_up().and_then(place) == Some(at + 1);
            let height = plan.height * if next { 2.0 } else { 1.0 };
            let now = handle.offset();
            let bounds = |top: gpui::Pixels, height: f32| {
                let size = gpui::size(width, px(height));
                gpui::Bounds::new(gpui::point(px(0.0), top), size)
            };
            let row = bounds(px(top) + now.y, height);
            let most = px((total - shown).max(0.0));
            let align = kit::reveal::Align::Least;
            let y = kit::reveal::offset_for(row, bounds(px(0.0), shown), now.y, most, align);
            handle.set_offset(gpui::point(px(0.0), y));
        }
    }
    let rows = plan.rows(root, run, &order, &handle, shown, true, window, cx);
    let mut messages = footer::notes("run-messages", run.notes(), cx);
    messages.extend(header::alerts(run, width, window, cx));
    let list = arrivals::drop_zone(
        kit::v_flex().flex_1().min_h_0().track_focus(&focus),
        "run-roster-drop",
        cx,
    )
    .child(kit::scroll_column("run-roster", rows).tracked(&handle));
    let main = kit::v_flex()
        .relative()
        .h_full()
        .w(width)
        .flex_none()
        .child(header::live(root, run, width, plan.scale, window, cx))
        .child(plan.labels(order.len()))
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(list)
        .children(kit::panes::message_footer("run-roster", messages))
        .child(kit::layer::room_end());
    super::with_panel(root, Side::Live, main, (room, reading), window, cx)
}

/// The head of the panel above Lookup or Notes: the name, Amount and the actions keep their place.
pub(crate) fn beside(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if root.app.page != crate::Page::Run {
        return None;
    }
    let focus = root
        .pages
        .run
        .beside_focus
        .get_or_insert_with(|| cx.focus_handle());
    let focus = focus.clone();
    let run = root.app.encounters.run()?;
    if !run.page.hide_panel || !super::is_running(run) {
        return None;
    }
    let inner = width - theme::M * 2.0 - theme::HAIRLINE_WIDTH;
    let id = "run-quick-dice".into();
    let dice = kit::menu::is_open(&id, window, cx).then(|| {
        let roller = div()
            .w(inner.min(px(420.0)))
            .p(theme::S)
            .child(dock::dice(run, cx));
        kit::menu::layer_for(&id, roller, window, cx).into_any_element()
    });
    let turn = dock::die_turn(run, window, cx);
    let head = kit::v_flex()
        .id("run-beside")
        .track_focus(&focus)
        .flex_none()
        .px(theme::M)
        .pt(theme::S);
    let head = super::page_keys(head, cx)
        .child(dock::render(run, Panel::Reference, inner, turn, window, cx))
        .child(panel::compact_actions(run, inner, turn, window, cx))
        .children(dice)
        .child(kit::rule());
    Some(head.into_any_element())
}

pub(crate) fn beside_has_keyboard(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    let focus = root.pages.run.beside_focus.as_ref();
    focus.is_some_and(|focus| focus.contains_focused(window, cx))
}
