//! The open fight: the round, whose turn it is, and the order of the turns with the HP.
use super::super::tile::{Body, Room, View};
use crate::encounter_run::Run;
use crate::gui::pages::run;
use crate::gui::theme::{ICON_SLOT, MIN_TARGET, S, Type, XS, colors};
use crate::gui::{icons, kit};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, div,
};

pub(super) fn view(room: &mut Room) -> View {
    let Some(run) = room.root.app.encounters.run() else {
        let open = room.page_link("Open Encounters", crate::Page::Encounters);
        return View::empty(crate::NO_FIGHT_OPEN, open);
    };
    let line = |ty, words| kit::text::one_line(ty, colors().text, words);
    let running = run::is_running(run);
    let round = run.state_words(false);
    let head = match run.current_name().filter(|_| running) {
        Some(turn) => format!("{round} · {turn}’s turn"),
        None if running => round,
        None => format!("{round} · {}", run.name),
    };
    let head = kit::h_flex()
        .h(MIN_TARGET)
        .w_full()
        .child(line(Type::Strong, head));
    let reminders = run.turn_reminders().filter(|_| running).map(|reminders| {
        if room.arranging {
            return line(Type::Strong, reminders.whole).into_any_element();
        }
        let width = room.content_width();
        let words = run::turn_reminder(room.id("reminders"), reminders, width, room.window);
        div()
            .id("fight-reminder")
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(kit::layer::in_window(words))
            .into_any_element()
    });
    let lines = if reminders.is_some() { 2.0 } else { 1.0 };
    let left = room.body_height - (MIN_TARGET + XS) * lines;
    let column = kit::v_flex()
        .gap(XS)
        .w_full()
        .child(head)
        .children(reminders)
        .children(order(run, running, left));
    if room.arranging {
        return View::body(Body::Content(column.into_any_element()));
    }
    let open = || room.on(|root, _: &gpui::ClickEvent, _, cx| root.show_page(crate::Page::Run, cx));
    let back = run::back_label(run);
    let button = kit::IconButton::new(room.id("open-fight"), icons::OPEN_OUT, back)
        .hint(format!("{back} (Enter)"))
        .on_click(open());
    let summary = column.id(room.id("fight-summary")).min_h(MIN_TARGET);
    let summary = summary.cursor_pointer().on_click(open());
    View {
        actions: vec![button.into_any_element()],
        ..View::body(Body::Content(summary.into_any_element()))
    }
}

/// The order of the turns. A tile without the room for all of them starts at the current one, and
/// the smallest says who is next.
fn order(run: &Run, running: bool, height: Pixels) -> Option<AnyElement> {
    let mut listed = run.state().listed();
    let fit = (height / MIN_TARGET).max(0.0) as usize;
    if listed.is_empty() || fit == 0 {
        return None;
    }
    let muted = |words| kit::text::one_line(Type::Small, colors().muted, words);
    let current = run.current().filter(|_| running);
    let more = listed.len().saturating_sub(fit);
    if more > 0 {
        if fit == 1 {
            return Some(muted(run.next_words()?).into_any_element());
        }
        let takes = |row: &usize| !run.state().sits_out(*row);
        let turns = listed.iter().filter(|row| takes(row)).count();
        let from = current.and_then(|current| listed.iter().position(|row| *row == current));
        listed[..turns].rotate_left(from.filter(|from| *from < turns).unwrap_or(0));
        listed.truncate(fit - 1);
    }
    let rows = listed.iter().map(|row| turn(run, *row, current));
    let more = (more > 0).then(|| {
        let words = format!("{} more", more + 1);
        kit::h_flex()
            .h(MIN_TARGET)
            .pl(ICON_SLOT)
            .child(muted(words))
    });
    let rows = kit::v_flex().w_full().children(rows).children(more);
    Some(rows.into_any_element())
}

fn turn(run: &Run, row: usize, current: Option<usize>) -> gpui::Div {
    let c = colors();
    let one = &run.rows()[row];
    let now = current == Some(row);
    let color = match run.state().sits_out(row) {
        _ if now => c.turn.current,
        true => c.muted,
        false => c.text,
    };
    let named =
        |icon, mark: &str| kit::target(icon, format!("{mark} mark of {}", one.shown_name()));
    let mark = now.then(|| {
        let icon = kit::icon(icons::NEXT, Type::Small, c.turn.current);
        named(icon, "Turn")
    });
    let ty = if now { Type::Strong } else { Type::Body };
    let name = kit::text::one_line(ty, color, one.shown_name());
    let conditions = one.conditions.iter().map(|condition| condition.name());
    let conditions = conditions.collect::<Vec<_>>().join(" · ");
    let conditions = (!conditions.is_empty()).then(|| {
        let words = kit::text::one_line(Type::Small, c.participant.condition, conditions);
        div().min_w_0().flex_1().child(words)
    });
    let state = kit::hp::word(one.hp(), one.max_hp);
    let state = state.map(|(icon, word, color)| named(kit::icon(icon, Type::Small, color), word));
    let name = div().min_w_0().child(name);
    let row = kit::h_flex()
        .h(MIN_TARGET)
        .w_full()
        .gap(XS)
        .child(div().w(ICON_SLOT).flex_none().children(mark))
        .child(
            kit::h_flex()
                .flex_1()
                .min_w_0()
                .gap(S)
                .child(name)
                .children(conditions),
        )
        .children(state)
        .child(kit::hp::readout(one.hp(), one.max_hp));
    kit::target(row, format!("turn of {}", one.shown_name()))
}
