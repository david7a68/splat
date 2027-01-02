//! The fight: the header, the roster with its messages, and the panel beside it. Lookup or Notes
//! in the panel's place has the head of the panel above it, with Amount where it was.
use super::{Side, arrivals, dock, footer, header, panel, roster};
use crate::encounter_run::{FocusTarget, Panel, Run};
use crate::gui::{SplatRoot, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
};
use theme::{Type, TypeFace};

#[derive(Clone, Copy)]
struct View {
    row: f32,
    room: f32,
    y: Pixels,
}

impl View {
    fn shows(self, at: usize) -> bool {
        let top = px(at as f32 * self.row) + self.y;
        top >= px(0.) && top + px(self.row) <= px(self.room)
    }
}

/// The view the DM chose can be past the end of the shorter rows beside Lookup.
/// Keep it apart from the view that fits until the DM scrolls or acts on a row.
pub(super) struct Place {
    fight: uuid::Uuid,
    rows: usize,
    selected: usize,
    chosen: View,
    drawn: View,
}

impl super::State {
    fn place_roster(&mut self, run: &Run, order: &[usize], row: f32, room: f32, reveal: bool) {
        let (fight, rows, selected) = (run.id(), order.len(), run.page.selected);
        let handle = &self.roster_scroll;
        let mut y = handle.offset().y;
        let keep = if !reveal
            && let Some(last) = &mut self.roster_place
            && last.fight == fight
        {
            if last.rows != rows
                || last.selected != selected
                || last.drawn.y.max(-handle.max_offset().y) != y
            {
                last.rows = rows;
                last.selected = selected;
                last.drawn.y = y;
                last.chosen = last.drawn;
            }
            if last.drawn.row == row && last.drawn.room == room {
                return;
            }
            // Keep the same part of the top row when the row height changes.
            y = last.chosen.y * (row / last.chosen.row);
            Some(last.chosen)
        } else {
            None
        };
        let most = px((row * rows as f32 - room).max(0.));
        y = y.max(-most);
        let place = |row| order.iter().position(|&index| index == row);
        if let Some(at) = place(run.key_row())
            && keep.is_none_or(|view| view.shows(at))
        {
            let next = run.next_up().and_then(place) == Some(at + 1)
                && keep.is_none_or(|view| view.shows(at + 1));
            let bounds = |top, height| {
                gpui::Bounds::new(
                    gpui::point(px(0.), top),
                    gpui::size(handle.bounds().size.width, px(height)),
                )
            };
            let target = bounds(px(at as f32 * row) + y, if next { row * 2. } else { row });
            y = kit::reveal::offset_for(
                target,
                bounds(px(0.), room),
                y,
                most,
                kit::reveal::Align::Least,
            );
        }
        handle.set_offset(gpui::point(px(0.), y));
        let drawn = View { row, room, y };
        self.roster_place = Some(Place {
            fight,
            rows,
            selected,
            chosen: keep.unwrap_or(drawn),
            drawn,
        });
    }
}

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
    // A narrow warning can wrap. Leave room before it appears so the rows stay put.
    let wrap = if width < header::NARROW {
        Type::Small.line_px()
    } else {
        px(0.)
    };
    let guess = f32::from(window.viewport_size().height - wrap) - 172.0;
    let line = f32::from(width - theme::SCROLL_BAR_WIDTH);
    let plan = roster::Plan::new(run, &order, line, guess, window);
    let host = super::roster_host(&root.ctx, cx);
    let drawn = f32::from(handle.bounds().size.height);
    let shown = if drawn > 1.0 { drawn } else { guess };
    root.pages
        .run
        .place_roster(run, &order, plan.height, shown, reveal);
    let rows = plan.rows(&host, run, &order, &handle, shown, true, window, cx);
    let mut messages = footer::roster_notes(run, width, cx);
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
