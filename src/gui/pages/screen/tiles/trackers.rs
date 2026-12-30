//! The trackers in play: each with its value and goal, what is due, and its actions.
use super::super::tile::{Body, Room, View};
use super::quick;
use crate::gui::kit;
use crate::gui::pages::trackers;
use crate::gui::theme::{L, LIST_MEASURE, MIN_TARGET, S, Type, XS, colors};
use crate::trackers::Trackers;
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{QuickAction, line_object};
use gpui::prelude::FluentBuilder;
use gpui::{AnyElement, IntoElement, ParentElement, Pixels, Styled, Window, div, px};
use std::collections::HashMap;

const NO_TRACKERS: &str = "No trackers in play";

/// The least of a line that its name keeps beside the actions.
const NAME_LEAST: Pixels = px(140.);

struct Line<'a> {
    id: String,
    name: String,
    value: String,
    goal: Option<String>,
    due: Vec<(NoticeRef, String)>,
    actions: Vec<&'a QuickAction>,
}

impl Line<'_> {
    fn value_width(&self, window: &Window) -> Pixels {
        let goal = self.goal.as_ref();
        let goal = goal.map(|goal| XS + kit::measure::width(window, Type::Small, goal));
        kit::measure::width(window, Type::NumeralLarge, &self.value) + goal.unwrap_or_default()
    }
}

fn lines(trackers: &Trackers) -> Vec<Line<'_>> {
    let rules = &trackers.rules;
    let mut due_rows: HashMap<_, Vec<_>> = HashMap::new();
    for due in &trackers.due_rows {
        let line = (due.notice.key.as_str(), due.notice.instance.as_deref());
        due_rows.entry(line).or_default().push(due);
    }
    let mut lines = Vec::new();
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        for line in def.instances() {
            let due = due_rows.get(&(tracker.key.as_str(), line));
            let due = due.into_iter().flatten();
            let due = due.map(|due| (due.notice.id.clone(), format!("Due: {}", due.short)));
            let shown = Line {
                id: line_object(&tracker.key, line),
                name: match line {
                    Some(line) => format!("{} · {line}", def.name),
                    None => def.name.clone(),
                },
                value: crate::design::whole(trackers.state.value(rules, &tracker.key, line)),
                goal: def.goal.map(|goal| format!("/ {goal}")),
                due: due.collect(),
                actions: trackers.actions_of(&tracker.key, line).collect(),
            };
            lines.push((!def.pin, shown));
        }
    }
    // The pinned ones come first, as in Trackers.
    lines.sort_by_key(|(more, _)| *more);
    lines.into_iter().map(|(_, line)| line).collect()
}

pub(super) fn view(room: &mut Room) -> View {
    if let Some(fault) = super::trackers_fault(room.root) {
        return fault;
    }
    let from = super::asked_in(&room.key);
    let focus = !room.arranging && room.root.app.trackers.take_focus_asking(&from);
    let tile = room.state().focus.clone();
    let lines = lines(&room.root.app.trackers);
    if lines.is_empty() {
        let open = (!room.arranging).then(|| {
            let open = room.link("open-trackers", "Open Trackers", |root, _, _| {
                trackers::show(root, None);
            });
            open.into_any_element()
        });
        return View::empty(NO_TRACKERS, open);
    }
    // The values stand in one column at the end, and the actions before it when each line has the
    // room.
    let window = &*room.window;
    let values = lines.iter().map(|line| line.value_width(window));
    let value = values.fold(px(0.), Pixels::max);
    let asking = room.root.app.trackers.asking(&from);
    let slot = |action: &QuickAction| {
        let ask = asking.filter(|ask| ask.asked.at_button(&action.reference));
        (ask, ask.is_some() || action.asks)
    };
    let available = room.content_width().min(LIST_MEASURE) - XS;
    let action_width = |room: &Room, line: &Line, compact| {
        let widths = line
            .actions
            .iter()
            .map(|action| quick::width(room, action, slot(action).1, compact));
        widths.sum::<Pixels>() + S * line.actions.len().saturating_sub(1) as f32
    };
    let beside = lines
        .iter()
        .all(|line| NAME_LEAST + S + action_width(room, line, false) + L + value <= available);
    // Enter in an amount field returns the keyboard to the tile. Until the next input,
    // the result identifies the row whose buttons must stay clear.
    let submitted = if !room.arranging && tile.is_focused(room.window) {
        let mut acts = room.root.app.trackers.acts.newest_first();
        acts.next().filter(|act| !act.id.input_since())
    } else {
        None
    };
    // The values keep clear of the scroll bar.
    let mut column = kit::v_flex().gap(S).w_full().max_w(LIST_MEASURE).pr(XS);
    for line in lines {
        // Under the name, trim the padding only if that saves the last wrap.
        let compact = !beside
            && action_width(room, &line, false) > available
            && action_width(room, &line, true) <= available;
        let mut keep_clear = submitted.is_some_and(|act| act.object == line.id);
        let mut actions = Vec::new();
        for action in line.actions.iter().filter(|_| !room.arranging) {
            let chosen = &action.reference;
            let (asked, asks) = slot(action);
            let words = quick::words(action, asks);
            if let Some(ask) = asked {
                actions.push(quick::amount(room, chosen, ask, &words, focus));
                continue;
            }
            let id = room.id(&quick::id_part(chosen));
            let stop = kit::focus::own_stop(&id, room.window, room.cx);
            keep_clear |= stop.is_focused(room.window);
            let (button, width) = quick::press(room, action, words, None);
            let button = if compact { button.compact() } else { button };
            actions.push(trackers::quick_button(button.track(&stop), width));
        }
        let row = draw(room, &line, value, beside, actions);
        column = column.child(row.when(keep_clear, |row| {
            row.relative().child(kit::results::keep_clear())
        }));
    }
    View::body(Body::Content(column.into_any_element()))
}

fn draw(
    room: &Room,
    line: &Line,
    width: Pixels,
    beside: bool,
    actions: Vec<AnyElement>,
) -> gpui::Div {
    let c = colors();
    let show = |part: &str, words: &str, notice: Option<NoticeRef>| {
        let id = room.id(&format!("{part}-{}", line.id));
        let press = room.on(move |root, _, _, _| trackers::show(root, notice.clone()));
        kit::Link::new(id, words.to_owned()).cut().on_click(press)
    };
    let name = if room.arranging {
        kit::text::one_line(Type::Body, c.text, line.name.clone()).into_any_element()
    } else {
        show("tracker", &line.name, None).into_any_element()
    };
    let name = div().flex_1().min_w_0().child(name);
    let number = kit::text(Type::NumeralLarge, c.text, line.value.clone());
    let goal = line.goal.clone().map(kit::secondary_text);
    let value = kit::h_flex()
        .flex_none()
        .w(width)
        .justify_end()
        .items_baseline()
        .gap(XS)
        .child(number)
        .children(goal);
    let value = value.when(!room.arranging, |value| {
        let target = crate::trackers::Target::Line(line.id.clone());
        value
            .relative()
            .child(super::super::tracker_target(room.root, target))
    });
    let described = [Some(line.value.as_str()), line.goal.as_deref()];
    let described = described
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let value = kit::target(value, format!("{}: {described}", line.name));

    let actions = (!actions.is_empty()).then(|| {
        let row = kit::wrapping_row().items_start().gap(S).children(actions);
        if beside {
            row.flex_none()
        } else {
            row.w_full()
        }
    });
    let (inside, under) = match beside {
        true => (actions, None),
        false => (None, actions),
    };
    let head = kit::h_flex()
        .w_full()
        .min_h(MIN_TARGET)
        .gap(S)
        .child(name)
        .children(inside)
        .child(value);
    let due = line.due.iter().filter(|_| !room.arranging);
    let due = due.map(|(notice, words)| {
        let id = crate::trackers::view::notice_id(notice);
        let link = show(&format!("due-{id}"), words, Some(notice.clone())).small();
        div().w_full().min_w_0().child(link)
    });
    // A press that makes a notice due leaves its button in place.
    kit::v_flex()
        .gap(XS)
        .w_full()
        .child(head)
        .children(under)
        .children(due)
}
