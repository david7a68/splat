//! The open fight: the round, whose turn it is, and the order of the turns with the HP.
use super::super::tile::{Body, Room, View};
use crate::encounter_run::Run;
use crate::gui::kit::{WithTooltip as _, measure};
use crate::gui::pages::run;
use crate::gui::theme::{
    Density, ICON_SLOT, MIN_TARGET, PARTY_SMALL, S, Type, TypeFace, XS, colors,
};
use crate::gui::{icons, kit};
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement,
    Styled, div, px,
};

pub(super) fn view(room: &mut Room) -> View {
    let Some(run) = room.root.app.encounters.run() else {
        let open = room.page_link("Open Encounters", crate::Page::Encounters);
        return View::empty("No fight open", open);
    };
    let line = |ty, words| kit::text::one_line(ty, colors().text, words);
    let running = run::is_running(run);
    let width = room.content_width();
    let round = run.state_words(false);
    let (head, hint) = match run.current_name().filter(|_| running) {
        Some(turn) => {
            let whole = format!("{round} · {turn}’s turn");
            if measure::width(room.window, Type::Strong, &whole) <= width {
                (whole, None)
            } else {
                let lead = format!("{round} · ");
                let left = width - measure::width(room.window, Type::Strong, &lead);
                let short = run::fit_name(room.window, Type::Strong, &turn, left);
                (format!("{lead}{short}"), Some(whole))
            }
        }
        None if running => (round, None),
        None => (format!("{round} · {}", run.name), None),
    };
    let mut title = line(Type::Strong, head).id(room.id("round"));
    if let Some(whole) = hint {
        title = title.with_tooltip(whole);
    }
    let head = kit::h_flex()
        .h(MIN_TARGET)
        .w_full()
        .child(title);
    let reminders = run.turn_reminders().filter(|_| running).map(|reminders| {
        if room.arranging {
            return line(Type::Strong, reminders.whole).into_any_element();
        }
        let words = run::turn_reminder(room.id("reminders"), reminders, width, room.window);
        div()
            .id("fight-reminder")
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(kit::layer::in_window(words))
            .into_any_element()
    });
    let mut left = room.body_height - MIN_TARGET - XS;
    if reminders.is_some() {
        left -= Density::Read.control() + XS;
    }
    let column = kit::v_flex()
        .gap(XS)
        .w_full()
        .child(head)
        .children(reminders)
        .children(order(room, run, left));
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
fn order(room: &Room, run: &Run, height: Pixels) -> Option<AnyElement> {
    let mut listed = run.state().listed();
    if listed.is_empty() || height < MIN_TARGET {
        return None;
    }
    // Start with the current turn. If every row fits, restore initiative order.
    let running = run::is_running(run);
    let current = run.current().filter(|_| running);
    let turns = listed.partition_point(|at| !run.state().sits_out(*at));
    let from = current.and_then(|at| listed[..turns].iter().position(|&row| row == at));
    let start = from.unwrap_or(0);
    listed[..turns].rotate_left(start);
    let next = run.next_up();
    let mut rows = Vec::new();
    let mut left = height;
    for &at in &listed {
        let row = turn(room, run, at, next);
        if row.height > left {
            break;
        }
        left -= row.height;
        rows.push(row);
    }
    let column = kit::v_flex().w_full();
    if rows.len() == listed.len() {
        rows[..turns].rotate_right(start);
        return Some(
            column
                .children(rows.into_iter().map(|row| row.content))
                .into_any_element(),
        );
    }

    // Keep a line for the count. When the next row does not fit, name it here.
    if left < MIN_TARGET {
        rows.pop();
    }
    // The heading can be the only mention of the current participant. The same
    // participant may also act next. Count each remaining roster row once.
    let hidden = listed[rows.len()..]
        .iter()
        .filter(|&&at| Some(at) != current && Some(at) != next)
        .count();
    let name_next = next.is_some_and(|at| !listed[..rows.len()].contains(&at));
    let show_next = name_next || (rows.is_empty() && running);
    let column = column.children(rows.into_iter().map(|row| row.content));
    let width = room.content_width();
    let muted = |words| kit::text::one_line(Type::Small, colors().muted, words);
    let footer = kit::h_flex().h(MIN_TARGET).w_full();
    let footer = if show_next {
        let words = run.next_words()?;
        let more = format!(" · {hidden} more");
        let need = measure::width(room.window, Type::Small, &more);
        if name_next
            && hidden > 0
            && width >= need + measure::width(room.window, Type::Small, &words)
        {
            footer.child(muted(format!("{words}{more}")))
        } else {
            let short = run::fit_name(room.window, Type::Small, &words, width);
            let cut = short != words;
            let mut label = muted(short).id(room.id("next"));
            if cut {
                label = label.with_tooltip(words);
            }
            footer.child(label)
        }
    } else if hidden == 0 {
        return Some(column.into_any_element());
    } else {
        footer.pl(ICON_SLOT).child(muted(format!("{hidden} more")))
    };
    Some(column.child(footer).into_any_element())
}

struct Turn {
    height: Pixels,
    content: gpui::Div,
}

fn turn(room: &Room, run: &Run, row: usize, next: Option<usize>) -> Turn {
    let c = colors();
    let one = &run.rows()[row];
    let now = run::is_running(run) && run.current() == Some(row);
    let color = match run.state().sits_out(row) {
        _ if now => c.turn.current,
        true => c.muted,
        false => c.text,
    };
    let name = one.shown_name();
    let ty = if now { Type::Strong } else { Type::Body };
    let window = &*room.window;
    let width = room.content_width();
    let first = name.split_whitespace().next().unwrap_or_default();
    let keep = measure::width(window, ty, first).min(ICON_SLOT * 3.);
    let mark = run::turn_mark(run, row, next);
    let state = kit::hp::word(one.hp(), one.max_hp);
    let state_width = state.map_or(px(0.), |(icon, _, _)| {
        measure::icon_width(window, Type::Small, icon) + XS
    });
    let state = run::hp_mark(one);
    let hp = |whole| {
        kit::hp::readout_in_slot(one.hp(), one.max_hp, px(0.), &PARTY_SMALL)
            .temp(one.temporary_hp, whole)
    };
    let room_for_name = width - ICON_SLOT - XS;
    let fits = |whole| room_for_name - XS - state_width - hp(whole).width(window);
    let full = fits(true);
    let short = if full < keep && one.temporary_hp > 0 {
        fits(false)
    } else {
        full
    };
    let below = short < keep;
    let whole = full >= keep || (below && state_width + hp(true).width(window) <= width);
    let free = if below {
        room_for_name
    } else if whole {
        full
    } else {
        short
    };
    let conditions = one.conditions.iter().map(|condition| condition.name());
    let conditions = conditions.collect::<Vec<_>>().join(" · ");
    let need = measure::width(window, Type::Small, &conditions) + S;
    let separate = !conditions.is_empty() && free < keep + need;
    let conditions = (!conditions.is_empty())
        .then(|| kit::text::one_line(Type::Small, c.participant.condition, conditions).min_w_0());
    let (inline, under) = if separate {
        (None, conditions)
    } else {
        (conditions, None)
    };
    let slot = if inline.is_some() { free - need } else { free };
    let shown = run::fit_name(window, ty, &name, slot);
    let mut label =
        kit::text::one_line(ty, color, shown.clone()).id(room.id(&format!("name-{row}")));
    if shown != name {
        label = label.with_tooltip(name.clone());
    }
    let label = kit::named_target(label, gpui::Role::Label, format!("Participant: {name}"));
    let named = kit::h_flex()
        .min_w_0()
        .flex_1()
        .gap(S)
        .child(label)
        .children(inline);
    let health = kit::h_flex()
        .flex_none()
        .gap(XS)
        .children(state)
        .child(hp(whole));
    let (beside, lower) = if below {
        (None, Some(health))
    } else {
        (Some(health), None)
    };
    let first = kit::h_flex()
        .w_full()
        .h(MIN_TARGET)
        .gap(XS)
        .child(div().w(ICON_SLOT).flex_none().children(mark))
        .child(named)
        .children(beside);
    let mut height = MIN_TARGET;
    if below {
        height += Type::Body.line_px();
    }
    if separate {
        height += Type::Small.line_px();
    }
    let content = kit::v_flex()
        .w_full()
        .h(height)
        .flex_none()
        .child(first)
        .children(lower.map(|hp| kit::h_flex().w_full().justify_end().child(hp)))
        .children(under);
    Turn {
        height,
        content: kit::target(content, format!("turn of {name}")),
    }
}
