//! The tracker notices that are due now, each with its own Done and Dismiss.
use super::super::tile::{Control, Room, RowAct, RowContent, RowControls, View};
use crate::gui::kit;
use crate::gui::pages::trackers;
use crate::gui::theme::{Density, L, MIN_TARGET, S, Type, TypeFace as _, XS, colors};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::DueRow;
use crate::trackers::{Act, Clock, Trackers, clock_now};
use gpui::{ParentElement, Pixels, Styled, Window, px};
use std::rc::Rc;

pub(crate) const NOTHING_DUE: &str = "Nothing is due";

struct Layout<'a> {
    below: bool,
    text_width: Pixels,
    lines: usize,
    summary: Option<&'a str>,
    /// Only Done has a separate link. Review opens Trackers itself.
    link: Option<&'static str>,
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
    !due.checks.is_empty() || due.rolls.iter().any(|roll| roll.left > 0)
}

fn has_menu(room: &Room, due: &DueRow) -> bool {
    due.notice.days.len() > 1 || (dismisses(due) && room.narrow())
}

struct Summary {
    full: String,
    short: String,
    changes: bool,
    rolls: bool,
}

fn summary(room: &Room, due: &DueRow) -> Summary {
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
    Summary {
        full,
        short: all,
        changes: !changes.is_empty(),
        rolls: rolls.is_some(),
    }
}

/// A toolbar below the words includes the link. Beside them, only Open adds a line.
fn under_words(below: bool, link: bool) -> Pixels {
    if below {
        Density::Read.control()
    } else if link {
        MIN_TARGET
    } else {
        px(0.)
    }
}

impl<'a> Layout<'a> {
    fn new(room: &Room, due: &DueRow, summary: &'a Summary) -> Self {
        let short = kit::measure::width(room.window, Type::Small, &summary.short);
        let below = Self::measure(room, due, summary, short, true);
        let beside = Self::measure(room, due, summary, short, false);
        // Prefer the shorter row only if it keeps both the action and its consequences.
        let shows = |layout: &Self| layout.summary.is_some() && short <= layout.text_width;
        let keeps_done = below.link.is_none() || beside.link.is_some();
        let keeps_summary = !shows(&below) || shows(&beside);
        let mut layout = if keeps_done
            && keeps_summary
            && beside.text_width >= MIN_TARGET
            && beside.height() <= below.height()
        {
            beside
        } else {
            below
        };
        // Keep the tools beside the longest line. A wrapping notice already
        // uses the whole measure, even when the tile cuts off its last lines.
        if !layout.below && layout.lines == 1 {
            let width = |ty, words| kit::measure::width(room.window, ty, words);
            let mut longest = width(Type::Body, &due.words);
            if let Some(words) = layout.summary {
                longest = longest.max(width(Type::Small, words));
            }
            if let Some(link) = layout.link {
                longest = longest.max(width(Type::Body, link));
            }
            layout.text_width = layout.text_width.min(longest.max(MIN_TARGET) + XS);
        }
        let spare = room.body_height - S - layout.extra();
        let most = (spare / Type::Body.line_px()).max(1.) as usize;
        layout.lines = layout.lines.min(most);
        layout
    }

    fn measure(
        room: &Room,
        due: &DueRow,
        summary: &'a Summary,
        short: Pixels,
        below: bool,
    ) -> Self {
        let window = &*room.window;
        let width = room.content_width() - S * 2. - XS;
        let gap = if below { XS } else { S };
        let aside = if has_menu(room, due) {
            gap + kit::IconButton::SIZE + XS
        } else if dismisses(due) {
            gap + button_width(window, "Dismiss") + L
        } else {
            px(0.)
        };
        let space = |label: &str| width - gap - button_width(window, label) - aside;
        let link_room = space(&due.finish);
        let fits = |words: &str| kit::measure::width(window, Type::Body, words) + XS <= link_room;
        let free = if below { width } else { link_room };
        let small = Type::Small.line_px();
        let spare = room.body_height - S - Type::Body.line_px();
        let controls = under_words(below, true);
        // Never offer Done when it would apply changes that the row cannot show.
        let hidden = summary.changes && (spare < controls + small || short > free);
        let link = if summary.rolls || hidden || !fits("Open") {
            None
        } else if fits("Open in Trackers") {
            Some("Open in Trackers")
        } else {
            Some("Open")
        };
        let free = if below || link.is_some() {
            free
        } else {
            space("Review")
        };
        let controls = under_words(below, link.is_some());
        let changes = (dismisses(due) && spare >= controls + small).then(|| {
            if kit::measure::width(window, Type::Small, &summary.full) <= free {
                summary.full.as_str()
            } else {
                summary.short.as_str()
            }
        });
        Self {
            below,
            text_width: free,
            lines: kit::measure::plain_lines(window, Type::Body, &due.words, free.max(MIN_TARGET)),
            summary: changes,
            link,
        }
    }

    fn extra(&self) -> Pixels {
        let controls = under_words(self.below, self.link.is_some());
        let summary = self.summary.map_or(px(0.), |_| Type::Small.line_px());
        controls + summary
    }

    fn height(&self) -> Pixels {
        let text = Type::Body.line_px() * self.lines as f32 + self.extra();
        S + text.max(Density::Read.control())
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
            (key, Layout::new(room, due, &summary(room, due)).height())
        });
        warned.into_iter().chain(notices).collect()
    };
    let source = Some(trackers.due_revision());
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
        notice(room, due, controls)
    }))
}

fn notice(room: &Room, due: &DueRow, controls: &RowControls) -> RowContent {
    let c = colors();
    let description = summary(room, due);
    let Layout {
        below,
        text_width,
        lines,
        summary,
        link,
    } = Layout::new(room, due, &description);
    let hover = if dismisses(due) {
        format!("{}\n{}", due.words, description.full)
    } else {
        due.words.clone()
    };
    let review = link.is_none();
    let label = if review { "Review" } else { &due.finish };
    let id = due.notice.id.clone();
    let open: RowAct = Rc::new(move |root, _, _| trackers::show(root, Some(id.clone())));
    let mut link = link.and_then(|words| controls.link(words, open.clone(), room));
    let under = link.take_if(|_| below);
    let words = kit::text::lines(Type::Body, c.text, due.words.clone(), lines);
    let words = if room.arranging {
        words
    } else {
        let target = crate::trackers::Target::Due(due.notice.id.clone());
        words
            .relative()
            .child(super::super::tracker_target(room.root, target))
    };
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(words)
        .children(summary.map(|words| kit::text::one_line(Type::Small, c.muted, words.to_owned())))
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
    if has_menu(room, due) {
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
    let aside = match has_menu(room, due) {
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
    RowContent {
        hover: Some(hover),
        button: Some(button),
        below,
        text_width: (!below).then_some(text_width),
        under,
        asides: Vec::from_iter((dismisses || !menu.is_empty()).then_some(aside)),
        menu,
        ..RowContent::new(format!("Open in Trackers: {}", due.short), content, open)
    }
}
