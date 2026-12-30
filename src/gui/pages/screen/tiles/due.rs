//! The tracker notices that are due now, each with its own Done and Dismiss.
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::gui::kit;
use crate::gui::pages::trackers;
use crate::gui::theme::{Density, L, S, Type, TypeFace as _, XS, colors};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::DueRow;
use crate::trackers::{Act, Clock, Trackers, clock_now};
use gpui::{ParentElement, Pixels, Styled, Window, px};
use std::rc::Rc;

pub(crate) const NOTHING_DUE: &str = "Nothing is due";

#[derive(Clone, Copy)]
struct Layout {
    below: bool,
    width: Pixels,
    free: Pixels,
    aside: Pixels,
    lines: usize,
    summary: bool,
}

fn button_width(window: &Window, label: &str) -> Pixels {
    kit::Button::quiet("measure", label.to_owned())
        .density(Density::Read)
        .width(window)
}

/// The rolls of the notice that the DM did not make yet.
fn rolls_left(due: &DueRow) -> Option<String> {
    let left: usize = due.rolls.iter().map(|roll| roll.left).sum();
    (left > 0).then(|| crate::design::count(left, "roll to make", "rolls to make"))
}

/// Done alone ends a notice that has nothing to apply and nothing to roll.
fn dismisses(due: &DueRow) -> bool {
    !due.checks.is_empty() || rolls_left(due).is_some()
}

fn has_menu(due: &DueRow, below: bool) -> bool {
    due.notice.days.len() > 1 || (dismisses(due) && below)
}

impl Layout {
    fn new(room: &Room, due: &DueRow) -> Self {
        let below = room.narrow();
        let width = room.content_width() - S * 2.0 - XS;
        let button = |label: &str| button_width(room.window, label);
        let aside = if has_menu(due, below) {
            kit::IconButton::SIZE + XS
        } else if dismisses(due) {
            button("Dismiss") + L
        } else {
            px(0.)
        };
        let done = button(&due.finish).max(button("Review"));
        let free = if below { width } else { width - done - aside };
        let (small, body) = (Type::Small.line_px(), Type::Body.line_px());
        let spare = room.body_height - S - Density::Read.control() - body;
        let summary = dismisses(due) && spare >= small;
        let spare = if summary { spare - small } else { spare };
        let most = 1 + f32::from(spare.max(px(0.)) / f32::from(body)) as usize;
        Self {
            below,
            width,
            free,
            aside,
            lines: kit::measure::plain_lines(room.window, Type::Body, &due.words, free).min(most),
            summary,
        }
    }

    fn height(self) -> Pixels {
        let summary = if self.summary {
            Type::Small.line_px()
        } else {
            px(0.)
        };
        S + Density::Read.control() + Type::Body.line_px() * self.lines as f32 + summary
    }
}

pub(super) fn view(room: &mut Room) -> View {
    if let Some(fault) = super::trackers_fault(room.root) {
        return fault;
    }
    let trackers = &room.root.app.trackers;
    let clock = trackers.state.clock_not_read.clone();
    let warning = match (clock.is_some(), trackers.due_incomplete()) {
        (false, false) => None,
        (true, false) => Some("Day notices paused"),
        (false, true) => Some("Some notices may be missing"),
        (true, true) => Some("Check rules and day count"),
    };
    if trackers.due_rows.is_empty() && warning.is_none() {
        return View::empty(NOTHING_DUE, None);
    }
    let first = usize::from(warning.is_some());
    let items = |room: &Room| {
        let height = S + Density::Read.control() + Type::Body.line_px();
        let warned = warning.map(|_| ("clock".to_owned(), height));
        let notices = room.root.app.trackers.due_rows.iter().map(|due| {
            #[cfg(test)]
            super::super::tests::rows::PLACED.with(|placed| placed.set(placed.get() + 1));
            let key = match &due.notice.id {
                NoticeRef::Value { change, at } => format!("value:{change}:{at}"),
                NoticeRef::Day { mark, day } => format!("day:{mark}:{day}"),
            };
            (key, Layout::new(room, due).height())
        });
        warned.into_iter().chain(notices).collect()
    };
    let source = Some(trackers.revision());
    View::body(room.rows(source, items, None, |room, at, controls| {
        if let Some(words) = warning.filter(|_| at == 0) {
            let open: RowAct = Rc::new(|root, _, _| trackers::show(root, None));
            let link = controls.link("Open Trackers", open.clone(), room);
            let content = kit::v_flex()
                .w_full()
                .child(kit::body_text(words))
                .children(link);
            return RowContent {
                hover: clock.clone(),
                ..RowContent::new(words, content, open)
            };
        }
        let due = &room.root.app.trackers.due_rows[at - first];
        notice(room, due, Layout::new(room, due), controls)
    }))
}

fn notice(room: &Room, due: &DueRow, layout: Layout, controls: &RowControls) -> RowContent {
    let c = colors();
    let window = &*room.window;
    let Layout {
        below,
        width,
        free,
        aside,
        lines,
        summary,
    } = layout;
    let fits = |words: &str| kit::measure::width(window, Type::Small, words) <= free;
    let trackers = &room.root.app.trackers;
    let ticked = due.checks.iter().filter(|(_, tick)| trackers.ticked(tick));
    let changes: Vec<_> = ticked.map(|(change, _)| change.as_str()).collect();
    let all = match changes.is_empty() {
        true => "no changes".to_owned(),
        false => changes.join(" · "),
    };
    let rolls = rolls_left(due);
    let (full, all) = match &rolls {
        Some(rolls) if changes.is_empty() => (rolls.clone(), rolls.clone()),
        Some(rolls) => (format!("{rolls} · Then {all}"), format!("{rolls} · {all}")),
        None => (format!("Done applies {all}"), all),
    };
    // Done acts only when no roll waits, and when the row can show every change that it makes.
    let hidden = rolls.is_some() || (!changes.is_empty() && !(summary && fits(&all)));
    let done = button_width(window, &due.finish);
    let review = hidden || (below && done + aside + button_width(window, "Open") > width);
    let label = if review { "Review" } else { &due.finish };
    let id = due.notice.id.clone();
    let open: RowAct = Rc::new(move |root, _, _| trackers::show(root, Some(id.clone())));
    // Review already opens this notice. Do not register a second Tab stop for it.
    let mut link = if review {
        None
    } else {
        let link_room = match below {
            // One gap is before the button, and one before the menu.
            true => free - done - aside - XS * 2.,
            false => free,
        };
        // The ring of a link that can be cut takes XS after its words.
        let long = "Open in Trackers";
        let fits = kit::measure::width(window, Type::Body, long) + XS <= link_room;
        controls.link(if fits { long } else { "Open" }, open.clone(), room)
    };
    let under = link.take_if(|_| below);
    let changes = summary.then(|| if fits(&full) { full.clone() } else { all });
    let words = kit::text::lines(Type::Body, c.text, due.words.clone(), lines);
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(words)
        .children(changes.map(|words| kit::text::one_line(Type::Small, c.muted, words)))
        .children(link);
    let act = |act: fn(&mut Trackers, &DueRow, Clock<'_>)| -> RowAct {
        let due = due.clone();
        Rc::new(move |root, _, _| {
            let now = clock_now(&mut root.app.timeline);
            act(&mut root.app.trackers, &due, now);
        })
    };
    let dismiss = act(|trackers, due, now| {
        let drawn = &due.notice;
        trackers.end(drawn, Act::Dismiss { drawn }, now);
    });
    let dismisses = dismisses(due);
    let mut menu = Vec::new();
    if has_menu(due, below) {
        menu.extend(dismisses.then(|| Control::new("Dismiss", "", dismiss.clone())));
        menu.extend(due.dismiss_series.as_ref().map(|label| {
            let all = act(|trackers, due, now| {
                let drawn = &due.notice;
                trackers.end(drawn, Act::DismissAll { drawn }, now);
            });
            Control::new(label, "", all)
        }));
    }
    let short = &due.short;
    let aside = match has_menu(due, below) {
        true => Control::new("", short, dismiss),
        false => {
            let name = format!("Dismiss {short} without applying changes");
            Control {
                hint: Some(name.clone()),
                ..Control::new("Dismiss", name, dismiss)
            }
        }
    };
    let aside = Control {
        key: dismisses.then_some("delete"),
        ..aside
    };
    let button = match review {
        true => Control::new(label, format!("Review in Trackers: {short}"), open.clone()),
        false => {
            let done = act(|trackers, due, now| {
                let ticks: Vec<_> = due.checks.iter().map(|(_, tick)| tick.clone()).collect();
                trackers.press_done(&due.notice, &ticks, now);
            });
            Control::new(label, format!("Done: {short}"), done)
        }
    };
    let hover = match dismisses {
        true => format!("{}\n{full}", due.words),
        false => due.words.clone(),
    };
    RowContent {
        hover: Some(hover),
        button: Some(button),
        below,
        under,
        asides: Vec::from_iter((dismisses || !menu.is_empty()).then_some(aside)),
        menu,
        ..RowContent::new(format!("Open in Trackers: {}", due.short), content, open)
    }
}
