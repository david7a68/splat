//! The tracker notices that are due now, each with its own Done and Dismiss.
use super::super::tile::{self, Aside, MenuChoice, Room, RowAct, RowButton, RowContent, View};
use crate::gui::pages::trackers::{self, measure};
use crate::gui::theme::{Density, L, S, Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{AskedIn, DueRow};
use gpui::{Context, ParentElement, Pixels, Styled, Window, px};
use std::rc::Rc;

pub(crate) const NOTHING_DUE: &str = "Nothing is due";

/// The room of one notice.
#[derive(Clone, Copy)]
struct Layout {
    /// The controls are under the words.
    below: bool,
    width: Pixels,
    /// The width of the words, and of the control at the end.
    free: Pixels,
    aside: Pixels,
    lines: usize,
    /// A line tells what Done changes.
    summary: bool,
}

fn button_width(window: &Window, label: &str) -> Pixels {
    kit::Button::quiet("measure", label.to_owned())
        .density(Density::Read)
        .width(window)
}

fn has_menu(due: &DueRow, below: bool) -> bool {
    due.notice.days.len() > 1 || (!due.checks.is_empty() && below)
}

impl Layout {
    fn new(room: &Room, due: &DueRow, window: &Window) -> Self {
        let below = room.narrow();
        let width = room.content_width() - S * 2.0 - XS;
        let aside = if has_menu(due, below) {
            kit::IconButton::SIZE + XS
        } else if !due.checks.is_empty() {
            button_width(window, "Dismiss") + L
        } else {
            px(0.)
        };
        let done = button_width(window, &due.finish).max(button_width(window, "Review"));
        let free = if below { width } else { width - done - aside };
        let mut layout = Self {
            below,
            width,
            free,
            aside,
            lines: 1,
            summary: false,
        };
        let spare = room.body_height - layout.height();
        layout.summary = !due.checks.is_empty() && spare >= Type::Small.line_px();
        let spare = (room.body_height - layout.height()).max(px(0.));
        let lines = 1 + f32::from(spare / f32::from(Type::Body.line_px())) as usize;
        layout.lines = measure::lines(window, Type::Body, &due.words, free).min(lines);
        layout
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

pub(super) fn view(
    root: &mut SplatRoot,
    room: &Room,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> View {
    if let Some(fault) = super::trackers_fault(root) {
        return fault;
    }
    let trackers = &root.app.trackers;
    let warning = match (
        trackers.state.clock_not_read.is_some(),
        trackers.due_incomplete(),
    ) {
        (false, false) => None,
        (true, false) => Some("Day notices paused"),
        (false, true) => Some("Some notices may be missing"),
        (true, true) => Some("Check rules and day count"),
    };
    let notices = trackers.due_rows.clone();
    if notices.is_empty() && warning.is_none() {
        return View::empty(NOTHING_DUE, None);
    }
    let layouts: Vec<_> = notices
        .iter()
        .map(|due| Layout::new(room, due, window))
        .collect();
    let warned = warning.map(|_| {
        (
            "clock".to_owned(),
            S + Density::Read.control() + Type::Body.line_px(),
        )
    });
    let items = notices.iter().zip(&layouts).map(|(due, layout)| {
        let key = match &due.notice.id {
            NoticeRef::Value { change, at } => format!("value:{change}:{at}"),
            NoticeRef::Day { mark, day } => format!("day:{mark}:{day}"),
        };
        (key, layout.height())
    });
    let items = warned.into_iter().chain(items).collect();
    let from = super::asked_in(&room.key);
    let row = |root: &mut SplatRoot,
               at: usize,
               controls: &tile::RowControls,
               window: &mut Window,
               cx: &mut Context<SplatRoot>| {
        let Some(at) = at.checked_sub(usize::from(warning.is_some())) else {
            let words = warning.unwrap_or_default();
            let open: RowAct = Rc::new(|root, _, _| trackers::show(root, None));
            let link = controls.link("Open Trackers", None, open.clone(), cx);
            let content = kit::v_flex()
                .w_full()
                .child(kit::body_text(words))
                .children(link);
            return RowContent {
                hover: root.app.trackers.state.clock_not_read.clone(),
                ..RowContent::new(words, content, open)
            };
        };
        notice(root, &notices[at], layouts[at], &from, controls, window, cx)
    };
    View::body(tile::rows(root, room, items, None, row, window, cx))
}

fn notice(
    root: &SplatRoot,
    due: &DueRow,
    layout: Layout,
    from: &AskedIn,
    controls: &tile::RowControls,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> RowContent {
    let c = colors();
    let Layout {
        below,
        width,
        free,
        aside,
        lines,
        summary,
    } = layout;
    let fits = |words: &str| kit::measure::width(window, Type::Small, words) <= free;
    let ticked = due
        .checks
        .iter()
        .filter(|(_, tick)| root.app.trackers.ticked(tick));
    let changes: Vec<_> = ticked.map(|(change, _)| change.as_str()).collect();
    let all = match changes.is_empty() {
        true => "no changes".to_owned(),
        false => changes.join(" · "),
    };
    let full = format!("Done applies {all}");
    // Done acts only when the row can show every change that it makes.
    let hidden = !changes.is_empty() && !(summary && fits(&all));
    let done = button_width(window, &due.finish);
    let review = hidden || (below && done + aside + button_width(window, "Open") > width);
    let label = if review { "Review" } else { &due.finish };
    let id = due.notice.id.clone();
    let open: RowAct = Rc::new(move |root, _, _| trackers::show(root, Some(id.clone())));
    let link_room = if below {
        free - button_width(window, label) - aside - XS
    } else {
        free
    };
    let long = "Open in Trackers";
    let long_fits = kit::measure::width(window, Type::Body, long) <= link_room;
    let mut link = controls.link(
        if long_fits { long } else { "Open" },
        None,
        open.clone(),
        cx,
    );
    let under = link.take_if(|_| below);
    let changes = summary.then(|| if fits(&full) { full.clone() } else { all });
    let content = kit::v_flex()
        .min_w_0()
        .w_full()
        .child(kit::text::lines(
            Type::Body,
            c.text,
            due.words.clone(),
            lines,
        ))
        .children(changes.map(|words| kit::text::one_line(Type::Small, c.muted, words)))
        .children(link);
    let act = |act: fn(&mut crate::trackers::Trackers, &DueRow, &AskedIn)| -> RowAct {
        let (due, from) = (due.clone(), from.clone());
        Rc::new(move |root, _, _| act(&mut root.app.trackers, &due, &from))
    };
    let dismiss = act(|trackers, due, from| trackers.press_dismiss(&due.notice, from));
    let choice = |label: &str, act| MenuChoice {
        label: label.to_owned(),
        blocked: None,
        rule_before: false,
        act,
    };
    let checks = !due.checks.is_empty();
    let mut menu = Vec::new();
    if has_menu(due, below) {
        menu.extend(checks.then(|| choice("Dismiss", dismiss.clone())));
        menu.extend(due.dismiss_series.as_ref().map(|label| {
            choice(
                label,
                act(|trackers, due, from| trackers.dismiss_all(&due.notice, from)),
            )
        }));
    }
    let (words, name) = match has_menu(due, below) {
        true => ("", due.short.clone()),
        false => (
            "Dismiss",
            format!("Dismiss {} without applying changes", due.short),
        ),
    };
    let asides = (checks || !menu.is_empty()).then(|| Aside {
        icon: None,
        label: words,
        name,
        key: checks.then_some("delete"),
        blocked: None,
        act: dismiss,
    });
    let button = RowButton {
        below,
        link: under,
        label: label.to_owned(),
        icon: None,
        hint: None,
        name: match review {
            true => format!("Review in Trackers: {}", due.short),
            false => format!("Done: {}", due.short),
        },
        act: match review {
            true => open.clone(),
            false => act(|trackers, due, from| {
                let ticks: Vec<_> = due.checks.iter().map(|(_, tick)| tick.clone()).collect();
                trackers.press_done(&due.notice, &ticks, from);
            }),
        },
    };
    let hover = match checks {
        true => format!("{}\n{full}", due.words),
        false => due.words.clone(),
    };
    RowContent {
        hover: Some(hover),
        button: Some(button),
        asides: asides.into_iter().collect(),
        menu,
        ..RowContent::new(format!("Open in Trackers: {}", due.short), content, open)
    }
}
