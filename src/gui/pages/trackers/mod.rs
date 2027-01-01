//! Trackers, a view of Lookup: the Due notices, each tracker with its values and actions, and the
//! coming day marks.
pub(crate) mod form;
pub(crate) mod history;
pub(crate) mod measure;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::Tone;
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, FOCUS_WIDTH, L, LIST_MEASURE, M, PANEL_MIN_WIDTH, RADIUS_CONTROL, S,
    SCROLL_BAR_WIDTH, Type, TypeFace, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{
    Asked, AskedIn, Asking, DueRow, RULES_ROUTE, RollKey, TrackerLine, notice_id,
};
use crate::trackers::{Act, Dated, Definition, Notice, RuleSource as _, Trackers, clock_now};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, prelude::*, px,
};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

const HERE: AskedIn = AskedIn::Trackers;
/// The field that finds a tracker.
const SEARCH: &str = "trackers-find";
/// The least width of the search with its button, and of the notice beside it.
const SEARCH_LEAST: Pixels = px(220.0);

enum Jump {
    Notice(NoticeRef),
    After(usize),
}

#[derive(Default)]
pub struct State {
    jump: Option<Jump>,
    rolled: Option<RollKey>,
    more_folded: bool,
    find: String,
    /// The control that had the keyboard last. Ctrl+T resumes there, else in Search.
    last: RefCell<Option<ElementId>>,
    pub(crate) resume: Cell<bool>,
    hold: Rc<Hold>,
    history: history::State,
    focus_name: bool,
    saved: Option<form::Saved>,
}

impl State {
    fn stop(&self, id: &ElementId, window: &mut Window, cx: &mut gpui::App) -> gpui::FocusHandle {
        let focus = kit::focus::own_stop(id, window, cx);
        if self.resume.get() && self.last.borrow().as_ref() == Some(id) {
            if self.hold.opening.get() {
                kit::focus::restore_if_visible(&focus, window, cx);
            } else {
                self.resume.set(false);
                window.focus(&focus, cx);
            }
        }
        if !self.resume.get() && focus.is_focused(window) {
            self.last.replace(Some(id.clone()));
        }
        focus
    }
}

/// The scroll. The trackers keep their place when a press changes the notices above them.
#[derive(Default)]
struct Hold {
    scroll: ScrollHandle,
    /// On opening at Due, a restored control may take focus only within this view.
    opening: Cell<bool>,
    visible: RefCell<HashSet<NoticeRef>>,
    top: Cell<Pixels>,
    pressed: Cell<bool>,
    /// Above zero: blank room above the notices. Below: how far a view that is too short scrolls.
    spare: Cell<Pixels>,
}

impl Hold {
    /// The spare room that is left after the DM scrolled.
    fn spare(&self) -> Pixels {
        let place = self.scroll.offset().y.min(px(0.0)) + self.spare.get().max(px(0.0));
        let spare = place.max(self.spare.get().min(px(0.0)));
        self.scroll.set_offset(point(px(0.0), place.min(px(0.0))));
        self.spare.set(spare);
        spare
    }

    fn drawn(&self, top: Pixels, window: &Window) {
        let moved = top - self.top.replace(top);
        if self.pressed.take() {
            let lead = self.spare.get().max(px(0.0));
            let place = self.scroll.offset().y + lead - moved;
            // Only a pointer on the trackers needs blank room above them.
            let pointed = self.scroll.bounds().contains(&window.mouse_position());
            let place = if pointed { place } else { place.min(lead) };
            self.scroll.set_offset(point(px(0.0), place.min(px(0.0))));
            self.spare.set(place);
            kit::refresh_next_frame(window);
        }
    }
}

fn name_id(name: String) -> ElementId {
    ElementId::Name(name.into())
}

/// An action's button. An action that asks keeps the `width` of its amount field.
pub(crate) fn quick_button(button: kit::Button, width: Option<Pixels>) -> AnyElement {
    let button = button.fit();
    match width {
        Some(width) => kit::flex_row()
            .w(width)
            .max_w_full()
            .child(button.full_width())
            .into_any_element(),
        None => button.into_any_element(),
    }
}

fn number_slot(
    window: &Window,
    field: kit::TextField,
    width: Pixels,
    ask: &Asking,
    focus: bool,
) -> gpui::Div {
    let field = if width >= measure::amount_width(window) {
        let hint = kit::secondary_text(ask.key())
            .w(measure::key_width(window))
            .text_right();
        field.trailing(hint)
    } else {
        field
    };
    div()
        .flex_none()
        .w(width)
        .h(CONTROL_HEIGHT)
        .child(field.tight().width(width))
        .children(
            (focus && window.last_input_was_keyboard())
                .then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
        )
}

/// An action's name and its amount field, in its button's place.
pub(crate) fn amount_in_place(
    window: &Window,
    words: &str,
    field: kit::TextField,
    width: Pixels,
    ask: &Asking,
    focus: bool,
) -> AnyElement {
    let room = width - S - crate::gui::theme::MIN_TARGET;
    let field = field.placeholder("Amount").name(words.to_owned());
    let name = kit::text::one_line(Type::Strong, colors().text, words.to_owned());
    let field_width = measure::amount_width(window).min(room);
    kit::v_flex()
        .w(width)
        .max_w_full()
        .child(
            kit::h_flex()
                .w_full()
                .gap(S)
                .h(Density::Read.control())
                .child(name.flex_1().min_w_0())
                .child(number_slot(window, field, field_width, ask, focus)),
        )
        .children(ask.warning().map(|why| warning(why.to_owned())))
        .into_any_element()
}

fn warning(words: impl Into<gpui::SharedString>) -> kit::Message {
    kit::Message::new(Tone::Warning, words).small()
}

/// Bring Lookup up for Trackers. False: the DM screen took the request, or nothing can show.
fn reveal(root: &mut SplatRoot, notice: Option<NoticeRef>) -> bool {
    if super::screen::request_trackers(root, notice) {
        return false;
    }
    match root.app.lookup.place() {
        crate::lookup::Place::Arranged => return false,
        crate::lookup::Place::Tile => super::screen::reveal_lookup(root),
        _ => root.app.notes_give_way(),
    }
    true
}

pub(crate) fn show(root: &mut SplatRoot, notice: Option<NoticeRef>) {
    if reveal(root, notice.clone()) {
        root.app.lookup.show_trackers();
        let state = &mut root.pages.trackers;
        state.jump = notice.map(Jump::Notice);
        state.find.clear();
        state.hold = Rc::default();
    }
}

pub(crate) fn resume_draft(root: &mut SplatRoot, owner: &str) {
    show(root, None);
    form::resume(root, owner);
}

pub(crate) fn toggle(root: &mut SplatRoot) {
    if reveal(root, None) {
        root.app.lookup.toggle_trackers();
        let state = &mut root.pages.trackers;
        state.jump = None;
        state.hold.spare.take();
        state.resume.set(root.app.lookup.on_trackers());
        if state.resume.get() && root.app.trackers.due() > 0 {
            state.find.clear();
            state.hold = Rc::default();
            state.hold.opening.set(true);
        }
    }
}

pub(crate) fn preview_data(root: &SplatRoot, limit: usize) -> Vec<String> {
    let trackers = &root.app.trackers;
    let due = trackers.due_rows.iter().map(|row| row.words.clone());
    let values = trackers.rules.trackers.iter().flat_map(|tracker| {
        let def = tracker.def.as_ref().ok();
        def.into_iter().flat_map(move |def| {
            def.instances().into_iter().map(move |line| {
                let number = trackers.state.value(&trackers.rules, &tracker.key, line);
                match line {
                    Some(line) => format!("{} · {line} · {number}", def.name),
                    None => format!("{} · {number}", def.name),
                }
            })
        })
    });
    due.chain(values).take(limit).collect()
}

pub(crate) fn keep_place(root: &mut SplatRoot) -> &mut Trackers {
    root.pages.trackers.hold.pressed.set(true);
    &mut root.app.trackers
}

/// An Undo or a Redo changed something of a notice that has scrolled out of view: show the notice,
/// so that the DM sees what the key did.
pub(crate) fn show_changed(root: &mut SplatRoot, owner: &str) {
    let hold = root.pages.trackers.hold.clone();
    let due = &root.app.trackers.due_rows;
    let mut hidden = due.iter().filter(|row| {
        let id = notice_id(&row.notice.id);
        let of_it = owner
            .strip_prefix(&*id)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
        of_it && !hold.visible.borrow().contains(&row.notice.id)
    });
    if let Some(row) = hidden.next() {
        let state = &mut root.pages.trackers;
        state.jump = Some(Jump::Notice(row.notice.id.clone()));
        state.find.clear();
        // The place that the press kept is that of other rows.
        state.hold = Rc::default();
    }
}

pub(crate) fn results(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let app = &root.app;
    let mut lines = kit::acts(
        "tracker-events",
        app.timeline
            .acts
            .newest_first()
            .filter(|act| app.trackers.shows_event(act.id)),
        cx,
        |root| &mut root.app.timeline,
        |book| &mut book.acts,
    );
    lines.extend(kit::acts(
        "tracker-forms",
        app.tracker_forms.acts.newest_first(),
        cx,
        |root| &mut root.app,
        |app| &mut app.tracker_forms.acts,
    ));
    lines.extend(kit::acts(
        "trackers-acts",
        app.trackers.acts.newest_first(),
        cx,
        keep_place,
        |trackers| &mut trackers.acts,
    ));
    lines
}

/// The whole view. The DM screen's Lookup tile has its own sides, title and no Close.
pub(crate) fn render_view(
    root: &mut SplatRoot,
    tile: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let panel = tile.is_none();
    let close = kit::IconButton::new("trackers-close", icons::CLOSE, "Close Trackers panel")
        .on_click(kit::clicked(cx, |root| root.app.lookup.close()));
    let mut sign = due_sign(root, cx);
    let title = panel.then(|| {
        kit::h_flex()
            .gap(S)
            .min_h(Density::Read.control())
            .child(kit::text(Type::Heading, colors().text, "Trackers"))
            .child(div().flex_1().min_w_0().children(sign.take()))
            .child(close)
    });
    let sides = if panel { M } else { px(0.0) };
    let width = tile
        .or_else(|| root.side_width(window, cx))
        .unwrap_or(PANEL_MIN_WIDTH);
    let room = width - sides * 2. - SCROLL_BAR_WIDTH;
    let body = render_body(root, sides, room, window, cx);
    root.pages.trackers.hold.opening.set(false);
    let search = kit::TextField::search_for(
        SEARCH,
        root.pages.trackers.find.clone(),
        "Find a tracker",
        "Find a tracker…",
        cx,
        |root, words| {
            let state = &mut root.pages.trackers;
            words.clone_into(&mut state.find);
            state.last.take();
            state.hold = Rc::default();
            // The search can hide the field of an amount, which holds the number keys.
            root.app.trackers.leave_trackers();
        },
    )
    .focus_selected(root.pages.trackers.resume.take())
    .clearable("trackers-clear-find", "Clear tracker search");
    let lookup = kit::Button::quiet("trackers-lookup", "Lookup")
        .hint("Search Lookup (Ctrl+K)")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| root.app.lookup.take_keyboard()));
    let search = kit::h_flex()
        .gap(XS)
        .child(div().min_w_0().flex_1().child(search))
        .child(lookup);
    // The notice goes under the search where the two have no room beside each other.
    let part = |line| div().min_w(SEARCH_LEAST).flex_1().child(line);
    let search = kit::wrapping_row()
        .gap(XS)
        .child(part(search.into_any_element()))
        .children(sign.map(|line| part(line.into_any_element())));
    kit::v_flex()
        .size_full()
        .when(panel, |view| view.pt(M))
        .child(
            kit::v_flex()
                .gap(XS)
                .px(sides)
                .pb(S)
                .children(title)
                .child(search),
        )
        .child(kit::rule())
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

fn render_body(
    root: &mut SplatRoot,
    sides: Pixels,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    form::follow_saved(root, window, cx);
    let footer = footer(root, cx);
    let make = root.app.campaigns.active_id().is_some()
        && !root.app.trackers.holds_none()
        && (root.app.trackers.in_play() || root.app.encounters.house_rule_notes() != Some(0));
    let add = make.then(|| {
        let handle = root.pages.trackers.stop(&form::NEW.into(), window, cx);
        kit::button::line([form::new(cx).focus_handle(&handle)])
            .px(sides)
            .py(S)
            .relative()
            .child(kit::results::keep_tools_clear())
    });
    let drafts = form::drafts(root, window, cx);
    let mut pending = root.app.encounters.pending_house_rules();
    let body = if let Some((title, words, button)) = setup(root, cx) {
        let words = pending.take().unwrap_or_else(|| words.to_owned());
        let id = if make { "trackers-setup" } else { form::NEW };
        let (state, id) = (&root.pages.trackers, ElementId::from(id));
        if state.resume.get() {
            state.last.replace(Some(id.clone()));
        }
        let button = button.focus_handle(&state.stop(&id, window, cx));
        div()
            .pt(S)
            .child(kit::empty_state(icons::BELL, title, words, Some(button)))
            .into_any_element()
    } else {
        body(root, room, window, cx)
    };
    let pending = pending.map(|words| {
        kit::Message::new(Tone::Info, words)
            .small()
            .action(rules_button("trackers-rules", cx))
    });
    let hold = &root.pages.trackers.hold;
    let (spare, view) = (hold.spare(), hold.scroll.bounds().size);
    let content = div()
        .px(sides)
        .pt(spare.max(px(0.0)))
        .pb(S)
        .children(pending)
        .children(drafts)
        .child(body);
    let content = content.when(spare < px(0.0), |all| all.min_h(view.height - spare));
    let column = kit::scroll_column("trackers-scroll", content).tracked(&hold.scroll);
    let column = column.ruled(footer.is_empty());
    let footer = kit::panes::message_footer("trackers-scroll", footer);
    kit::v_flex()
        .size_full()
        .child(div().flex_1().min_h_0().child(column))
        .children(footer.map(|footer| footer.px(sides)))
        .children(add)
        .into_any_element()
}

/// Name the first hidden notice without taking any height from the list.
fn due_sign(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<gpui::Stateful<gpui::Div>> {
    let due = &root.app.trackers.due_rows;
    if due.is_empty() {
        return None;
    }
    let hold = root.pages.trackers.hold.clone();
    let visible = hold.visible.take();
    let hidden = due.iter().find(|row| !visible.contains(&row.notice.id));
    let mut line = kit::h_flex()
        .id("trackers-sign")
        .w_full()
        .gap(S)
        .h(Density::Read.control());
    if let Some(row) = hidden {
        let words = row.is_due();
        let id = row.notice.id.clone();
        let show = kit::Button::quiet("trackers-show-due", "Show")
            .density(Density::Read)
            .hint(words.clone())
            .on_click(kit::clicked(cx, move |root| show(root, Some(id.clone()))));
        line = line
            .child(
                kit::text::one_line(Type::Body, colors().text, words)
                    .min_w_0()
                    .flex_1(),
            )
            .child(show);
    }
    Some(line.child(kit::on_paint(move |_, window, _| {
        if *hold.visible.borrow() != visible {
            kit::refresh_next_frame(window);
        }
    })))
}

const NONE_YET: (&str, &str) = (
    "No trackers yet",
    "Keep a count and get a reminder when it reaches a number.",
);

fn setup(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<(&'static str, &'static str, kit::Button)> {
    let app = &root.app;
    if app.campaigns.active_id().is_none() {
        let button = root.campaign_first("trackers-campaign", cx);
        let words = match app.campaigns.all().is_empty() {
            true => "Create a campaign to use its trackers.",
            false => "Open a campaign to use its trackers.",
        };
        return Some(("No campaign open", words, button));
    }
    if app.trackers.in_play() {
        return None;
    }
    if app.encounters.house_rule_notes() == Some(0) {
        return Some((NONE_YET.0, NONE_YET.1, form::new(cx)));
    }
    let words = "Turn one on to see its trackers here.";
    Some((
        "No house rules in play",
        words,
        rules_button("trackers-rules", cx),
    ))
}

fn rules_button(id: impl Into<ElementId>, cx: &Context<SplatRoot>) -> kit::Button {
    kit::Button::secondary(id, RULES_ROUTE).on_click(kit::clicked(cx, |root| {
        root.app.open_campaign(crate::CampaignTab::RunSettings)
    }))
}

fn footer(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Vec<AnyElement> {
    let mut footer = if root.app.page == crate::Page::Screen {
        Vec::new()
    } else {
        results(root, cx)
    };
    let beside_settings = root.app.page == crate::Page::Campaign
        && root.app.campaign_tab() == crate::CampaignTab::RunSettings;
    if !beside_settings {
        let made = root.app.encounters.made_rule();
        let made = super::encounters::settings::acts("trackers-made-rule", made, cx);
        if root.app.page == crate::Page::Screen {
            super::screen::embed(root, made);
        } else {
            footer.extend(made);
        }
    }
    footer
}

fn body(
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let jump = root.pages.trackers.jump.take();
    let rolled = root.pages.trackers.rolled.take();
    let readable = root.app.trackers.fault().is_none();
    let focus_field = readable && root.app.trackers.take_focus_asking(&HERE);
    let mut back = root.app.lookup.take_tracker_focus();
    let trackers = &root.app.trackers;
    if let Some(fault) = trackers.fault() {
        let mut message = kit::Message::new(Tone::Error, fault);
        let asking = trackers.asking(&HERE);
        if trackers.unreadable.is_some() {
            message = message.action(
                kit::Button::quiet("trackers-read-again", "Try again")
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| root.app.trackers.read_again())),
            );
            if let Some(path) = trackers.ledger_path() {
                message = message.action(kit::OpenFile::Show(path).link("trackers-show-file"));
            }
            if let Some(words) = asking.and_then(|ask| ask.hidden_value(&trackers.rules)) {
                message = message.detail(kit::secondary_text(words));
            }
        }
        let problem = asking.and_then(Asking::hidden_warning);
        return div()
            .pt(S)
            .child(message)
            .children(problem.map(|why| warning(why.to_owned())))
            .into_any_element();
    }
    let rules = &trackers.rules;
    if let Some(Jump::Notice(NoticeRef::Day { mark, .. })) = &jump
        && !trackers.due_rows.iter().any(|row| &row.notice.key == mark)
        && let Some(day) = rules.day_marks.iter().find(|day| &day.key == mark)
    {
        back = Some((day.note, mark.clone()));
    }
    let view = View {
        room,
        trackers,
        rolled,
        asking: trackers.asking(&HERE),
        focus_field,
        back,
        state: &root.pages.trackers,
    };
    let mut column = kit::v_flex().w_full();
    if trackers.due_incomplete() {
        let words = "Some notices may be missing. Check the rules below.";
        column = column.child(div().pt(S).child(warning(words)));
    }
    let paused = trackers.state.clock_not_read.as_ref();
    if let Some(why) = paused {
        let words = format!("{why} No day mark shows until the Timeline is read.");
        column = column.child(div().pt(S).child(kit::Message::new(Tone::Error, words)));
    }
    let query = root.pages.trackers.find.trim().to_lowercase();
    let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let due: Vec<_> = trackers
        .due_rows
        .iter()
        .filter(|row| {
            let rolls = row.rolls.iter().flat_map(|roll| {
                let label = std::iter::once(&roll.label);
                label.chain(&roll.notes).chain(&roll.results)
            });
            let mut words = [&row.short, &row.words].into_iter().chain(rolls);
            words.any(|words| matches(words)) || row.other_results.iter().any(|w| matches(w))
        })
        .collect();
    let first = paused.is_none();
    if !due.is_empty() {
        let heading = kit::group_heading("Now due", due.len(), first);
        column = column.child(heading.when(first, |heading| heading.pt(S)));
    }
    let target = match jump {
        Some(Jump::Notice(id)) => due.iter().position(|row| row.notice.id == id),
        Some(Jump::After(at)) => match kit::pane_step::neighbor(at, due.len()) {
            Some(at) => Some(at),
            None => {
                view.state.last.take();
                view.state.resume.set(true);
                None
            }
        },
        None => None,
    };
    for (at, row) in due.iter().enumerate() {
        let jump = target == Some(at);
        let day = rules.day_marks.iter().find(|day| day.key == row.notice.key);
        let notice = kit::v_flex()
            .children(day.map(|day| view.day_heading(day, None, window, cx)))
            .child(due_row(&view, row, at, jump, window, cx));
        column =
            column
                .children((at > 0).then(|| kit::rule().my(XS)))
                .child(kit::reveal::revealed(
                    notice,
                    jump.then_some(kit::reveal::Align::Top),
                ));
    }
    // A match of the tracker or of an action shows all its lines, else only the lines that match.
    let mut pinned = Vec::new();
    let mut more = Vec::new();
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        let all = matches(&def.name) || def.quick.iter().any(|quick| matches(&quick.label));
        let mut lines = def.instances();
        lines.retain(|line| all || line.is_some_and(matches));
        if !lines.is_empty() {
            let list = if def.pin { &mut pinned } else { &mut more };
            list.push((&tracker.key, tracker.note, def, lines));
        }
    }
    let scheduled: Vec<_> = rules
        .day_marks
        .iter()
        .filter_map(|day| {
            let mark = day.def.as_ref().ok()?;
            let due = trackers
                .due_rows
                .iter()
                .any(|row| row.notice.key == day.key);
            if due || !matches(mark.title()) {
                return None;
            }
            let finished = mark.at.zip(trackers.state.finished_days.get(&day.key));
            Some(match (finished, trackers.next_day(day)) {
                (Some((at, result)), _) => (day, "Finished", Some(format!("Day {at} · {result}"))),
                (None, Some(next)) => (day, "Coming up", Some(format!("Next on Day {next}"))),
                (None, None) => (day, "Day marks", None),
            })
        })
        .collect();
    let empty = pinned.is_empty() && more.is_empty() && due.is_empty() && scheduled.is_empty();
    if empty && !query.is_empty() {
        let none = kit::NoMatches::new(SEARCH, "trackers", &root.pages.trackers.find);
        column = column.child(div().pt(S).child(none));
    } else if trackers.holds_none() {
        let focus = view.state.stop(&form::NEW.into(), window, cx);
        let (title, words) = NONE_YET;
        let new = Some(form::new(cx).focus_handle(&focus));
        let none = kit::empty_state(icons::BELL, title, words, new);
        column = column.child(div().pt(S).pb(M).child(none));
    } else if empty && first && !trackers.due_incomplete() {
        column = column.child(kit::body_text("Nothing is due"));
    }
    let fold = !pinned.is_empty() && !more.is_empty() && query.is_empty();
    if fold {
        let first = first && due.is_empty();
        let heading = kit::group_heading("Pinned", 0, first);
        column = column.child(heading.when(first, |heading| heading.pt(S)));
    }
    let hold = view.state.hold.clone();
    let start = kit::on_prepaint(move |at, window, _| hold.drawn(at.top(), window));
    column = column.child(kit::gap(px(0.0)).child(start));
    let folded = fold && root.pages.trackers.more_folded;
    let mut rows = pinned
        .iter()
        .chain(more.iter().filter(|_| !folded))
        .peekable();
    let mut previous = None;
    while let Some((key, note, def, lines)) = rows.next() {
        let neighbour = rows.peek().map(|row| row.0).or(previous);
        previous = Some(key);
        column = column.child(view.tracker((*note, key, def), lines, neighbour, window, cx));
        if fold && def.pin && rows.peek().is_none_or(|row| !row.2.pin) {
            column = column.child(focused_heading(
                "trackers-more".into(),
                "More trackers",
                more.len(),
                !folded,
                Some(view.state.stop(&"trackers-more".into(), window, cx)),
                kit::on_edit(cx, |root, open| root.pages.trackers.more_folded = !open),
            ));
        }
    }
    for heading in ["Coming up", "Finished", "Day marks"] {
        let mut group = scheduled.iter().filter(|day| day.1 == heading).peekable();
        if group.peek().is_some() {
            column = column.child(kit::group_heading(heading, 0, false));
        }
        for (day, _, status) in group {
            column = column.child(view.day_heading(day, status.clone(), window, cx));
        }
    }
    for (note, name) in &rules.empty_notes {
        let words = format!("{name} has no trackers or day marks.");
        column = column.child(
            kit::v_flex()
                .pt(S)
                .items_start()
                .child(kit::body_text(words))
                .child(kit::button::line([open_note("empty", *note, cx)])),
        );
    }
    let index = root.app.lookup.index();
    for (at, (note, problem)) in trackers.problems.iter().enumerate() {
        let id = format!("problem-{at}");
        let found = |note| {
            index
                .as_ref()
                .is_some_and(|index| index.note(note).is_some())
        };
        let open = note.map(|note| match found(note) {
            true => open_note(&id, note, cx),
            false => rules_button(name_id(format!("trackers-rules-{id}")), cx),
        });
        let message = open
            .into_iter()
            .fold(warning(problem.clone()), kit::Message::action);
        column = column.child(div().pt(S).child(message));
    }
    column.into_any_element()
}

fn focused_heading(
    id: ElementId,
    title: &str,
    count: usize,
    open: bool,
    focus: Option<gpui::FocusHandle>,
    on_toggle: impl Fn(&bool, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let label = kit::text::group_label(title.to_owned(), count);
    let heading = kit::FoldHeading::new(id, title.to_owned(), open)
        .small()
        .focus_handle(focus)
        .on_toggle(on_toggle);
    div().mt(L).child(heading.child(label))
}

/// One notice: its words, its rolls with their results, its proposed changes, then Done.
fn due_row(
    view: &View<'_>,
    row: &DueRow,
    at: usize,
    jump: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let trackers = view.trackers;
    let id = |part: &str| name_id(format!("trackers-due-{}-{part}", notice_id(&row.notice.id)));
    // A jump gives the keyboard to the first control that can act.
    let mut first = jump;
    let mut stop = |id: &ElementId, acts: bool, window: &mut Window, cx: &mut gpui::App| {
        let focus = view.state.stop(id, window, cx);
        if acts && std::mem::take(&mut first) {
            window.focus(&focus, cx);
            kit::focus::restored(&focus, window, cx);
        }
        focus
    };
    let hold = view.state.hold.clone();
    let notice = row.notice.id.clone();
    let words = kit::body_text(row.under_heading.as_ref().unwrap_or(&row.words).clone())
        .relative()
        .child(kit::on_prepaint(move |bounds, window, _| {
            let view = hold
                .scroll
                .bounds()
                .intersect(&window.content_mask().bounds);
            if view.contains(&bounds.origin) && bounds.top() + Type::Body.line_px() <= view.bottom()
            {
                hold.visible.borrow_mut().insert(notice);
            }
        }));
    let results = |lines: &[String], reveal: Option<usize>| {
        let lines = lines.iter().enumerate().map(|(at, line)| {
            kit::body_text(line.clone()).children(
                (Some(at) == reveal).then(|| kit::reveal::reveal(kit::reveal::Align::Least)),
            )
        });
        kit::v_flex().pl(L).children(lines)
    };
    let mut block = kit::v_flex().gap(XS).pb(XS);
    for (slot, roll) in row.rolls.iter().enumerate() {
        let roll_id = id(&format!("roll-{slot}"));
        let focus = stop(&roll_id, roll.blocked.is_none(), window, cx);
        let typed = trackers.typed_roll(&roll.key).to_owned();
        let submit = |automatic| {
            let (notice, roll) = (row.notice.clone(), roll.clone());
            move |root: &mut SplatRoot| {
                let now = clock_now(&mut root.app.timeline);
                let trackers = &mut root.app.trackers;
                trackers.roll(&notice, &roll, automatic, now);
                root.pages.trackers.rolled = Some(roll.key.clone());
                // With the last name the button goes, and the keyboard goes on in the notice.
                let row = trackers.due_rows.iter().find(|r| r.notice.id == notice.id);
                let mut rolls = row.into_iter().flat_map(|row| &row.rolls);
                if rolls.any(|now| now.key.1 == roll.key.1 && now.blocked.is_some()) {
                    root.pages.trackers.jump = Some(Jump::Notice(notice.id.clone()));
                }
            }
        };
        let label = roll.label.strip_prefix("Roll ").unwrap_or(&roll.label);
        let warned = roll.warning(&typed).map(warning);
        // Each name has its result under the table: there is nothing more to roll.
        let controls = if roll.blocked.is_some() {
            kit::secondary_text(label.to_owned())
        } else {
            // Keep the table and the die visible as Roll becomes Use roll. Reserve both
            // labels so that typing never moves the field or a button beside it.
            let manual = format!("Use roll · {label}");
            let shown = if typed.trim().is_empty() {
                roll.label.clone()
            } else {
                manual.clone()
            };
            let dice = roll
                .field_die
                .as_ref()
                .map_or(String::new(), |die| format!(" ({die})"));
            let next = roll
                .key
                .3
                .as_deref()
                .map_or(String::new(), |next| format!(" · {next}"));
            let name = format!("{} · {shown}{dice}{next}", row.short);
            let subject = format!("{label}{dice} · {}{next}", row.short);
            let button = |shown: String, reserve: String| {
                kit::Button::quiet(roll_id.clone(), shown)
                    .reserve_label(reserve)
                    .icon(icons::DICE)
                    .density(Density::Read)
            };
            let mut press = button(shown, manual);
            if press.width(window) > view.room {
                block = block.child(kit::body_text(label.to_owned()));
                press = button(kit::field::roll_label(&typed, "Roll"), "Use roll".into());
            }
            let button = press
                .focus_handle(&focus)
                .name(name)
                .on_click(kit::clicked(cx, submit(true)));
            let (edited, cleared) = (roll.key.clone(), roll.key.clone());
            let filled = !typed.is_empty();
            let clear = kit::on_act(cx, move |root| root.app.trackers.type_roll(&cleared, ""));
            let field = kit::field::roll(id(&format!("enter-{}", roll.key.1)), typed, &subject)
                .when_some(roll.field_die.as_ref(), |field, die| {
                    field
                        .placeholder("Enter")
                        .trailing(kit::secondary_text(die.clone()).flex_none())
                })
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    root.app.trackers.type_roll(&edited, words);
                }))
                .when(filled, |field| field.on_escape(clear))
                .on_enter(kit::on_act(cx, submit(false)));
            let controls = kit::button::flush_toolbar(button).flex_wrap();
            controls.child(field)
        };
        // The roll that was made is the last one of its notice and table, also after a sync. A
        // wrong die adds none.
        let made = |key: &&RollKey| (&key.0, &key.1) == (&roll.key.0, &roll.key.1);
        let rolled = view.rolled.as_ref().filter(made);
        let rolled = rolled.filter(|key| roll.key.2 > key.2);
        let reveal = rolled.and_then(|_| roll.results.len().checked_sub(1));
        block = block
            .child(controls)
            .children(warned)
            .children(roll.notes.iter().cloned().map(kit::secondary_text))
            .children((!roll.results.is_empty()).then(|| results(&roll.results, reveal)));
    }
    if !row.other_results.is_empty() {
        block = block.child(results(&row.other_results, None));
    }
    for (words, tick) in &row.checks {
        let on = trackers.ticked(tick);
        let check = id(&format!("check-{:?}", tick.1));
        let focus = stop(&check, true, window, cx);
        let tick = tick.clone();
        let checkbox = kit::Checkbox::new(check, words.clone(), on)
            .focus_handle(&focus)
            .on_click(kit::clicked(cx, move |root| {
                root.app.trackers.set_ticked(&tick, !on)
            }));
        block = block.child(checkbox);
    }
    let done = id("done");
    let focus = stop(&done, true, window, cx);
    let notice = row.notice.clone();
    let ticks: Vec<_> = row.checks.iter().map(|(_, tick)| tick.clone()).collect();
    let done = kit::Button::quiet(done, row.finish.clone())
        .focus_handle(&focus)
        .name(format!("Done: {}", row.short))
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            let now = clock_now(&mut root.app.timeline);
            root.app.trackers.press_done(&notice, &ticks, now);
            root.pages.trackers.jump = Some(Jump::After(at));
        }));
    let mut finish = kit::flex_row()
        .flex_none()
        .items_center()
        .gap(XS)
        .child(done);
    let end = |act: for<'a> fn(&'a Notice) -> Act<'a>| {
        let notice = row.notice.clone();
        move |root: &mut SplatRoot| {
            let now = clock_now(&mut root.app.timeline);
            root.app.trackers.end(&notice, act(&notice), now);
            root.pages.trackers.jump = Some(Jump::After(at));
        }
    };
    if !row.checks.is_empty() || row.dismiss_series.is_some() {
        let mut menu = kit::MenuButton::more(id("menu"), id("more"), &row.short);
        if !row.checks.is_empty() {
            let dismiss = kit::MenuItem::new("Dismiss")
                .detail("End this notice and apply no change.")
                .on_click(kit::clicked(cx, end(|drawn| Act::Dismiss { drawn })));
            menu = menu.item(dismiss);
        }
        if let Some(label) = &row.dismiss_series {
            let all = kit::MenuItem::new(label.clone());
            let press = end(|drawn| Act::DismissAll { drawn });
            menu = menu.item(all.on_click(kit::clicked(cx, press)));
        }
        finish = finish.child(menu);
    }
    if row.rolls.is_empty() && row.checks.is_empty() && row.other_results.is_empty() {
        return kit::flex_row()
            .items_end()
            .gap(S)
            .pb(XS)
            .child(words.flex_1().min_w_0().pb(XS))
            .child(finish);
    }
    kit::v_flex()
        .child(words)
        .child(block)
        .child(kit::flex_row().justify_end().child(finish))
}

fn open_note(id: &str, note: uuid::Uuid, cx: &Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet(name_id(format!("trackers-note-{note}-{id}")), "Open note")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| root.app.lookup.open_id(note)))
}

struct View<'a> {
    room: Pixels,
    rolled: Option<RollKey>,
    trackers: &'a Trackers,
    asking: Option<&'a Asking>,
    focus_field: bool,
    /// The member to reveal after a visit to History or a jump to a future mark.
    back: Option<(uuid::Uuid, String)>,
    state: &'a State,
}

impl View<'_> {
    fn history_button(
        &self,
        name: &str,
        note: uuid::Uuid,
        key: &str,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> (gpui::Div, Pixels) {
        let id = name_id(format!("trackers-history-{note}-{key}"));
        let focus = self.state.stop(&id, window, cx);
        let back = self.back.as_ref();
        let back = back.is_some_and(|(owner, member)| *owner == note && member == key);
        if back {
            window.focus(&focus, cx);
        }
        let label = format!("History of {name}");
        let member = key.to_owned();
        let button = kit::Button::quiet(id, "")
            .icon(icons::TRACKER_HISTORY)
            .density(Density::Read)
            .name(label.clone())
            .hint(label)
            .hint_beside_pane()
            .track(&focus)
            .on_click(kit::clicked(cx, move |root| {
                root.app.lookup.open_tracker_history(note, member.clone());
            }));
        let width = button.width(window);
        let history = div()
            .flex_none()
            .child(button)
            .children(back.then(|| kit::reveal::reveal(kit::reveal::Align::Top)));
        (history, width)
    }

    fn day_heading(
        &self,
        day: &Dated,
        status: Option<String>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let title = self.trackers.rules.day_title(&day.key).to_owned();
        let (history, _) = self.history_button(&title, day.note, &day.key, window, cx);
        let words = kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::text(Type::Strong, colors().text, title))
            .children(status.map(kit::secondary_text));
        kit::h_flex().gap(S).child(words).child(history)
    }

    fn tracker(
        &self,
        (note, key, def): (uuid::Uuid, &str, &Definition),
        lines: &[Option<&str>],
        neighbour: Option<&String>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let title = |name: &str| kit::text(Type::Strong, colors().text, name.to_owned());
        let (history, history_width) = self.history_button(&def.name, note, key, window, cx);
        let menu = form::menu(self.state, note, key, &def.name, neighbour, window, cx);
        let mut history = Some(kit::h_flex().flex_none().child(history).child(menu));
        let mut block = kit::v_flex().pb(S);
        let grouped = !def.per.is_empty();
        let (room, aside, gap) = if grouped {
            block = block.max_w(LIST_MEASURE);
            (self.room.min(LIST_MEASURE) - XS, None, XS)
        } else {
            (self.room, Some(history_width + kit::IconButton::SIZE), S)
        };
        let row = || kit::h_flex().gap(S).min_h(Density::Read.control());
        if grouped {
            let name = title(&def.name).flex_1().min_w_0();
            block = block.child(row().child(name).children(history.take()));
        }
        // With no actions, line up the counts just beyond the longest visible name.
        let name_width = (grouped && def.quick.is_empty()).then(|| {
            lines
                .iter()
                .flatten()
                .map(|line| kit::measure::width(window, Type::Strong, line))
                .fold(px(0.), Pixels::max)
        });
        for line in lines {
            let (value, width, problem) = self.value(key, def, *line, window, cx);
            let (buttons, widths, focused) = self.actions(key, *line, window, cx);
            let actions = (!buttons.is_empty())
                .then(|| kit::wrapping_row().gap_x(gap).gap_y(XS).children(buttons));
            let keep_clear = |row: gpui::Div| {
                row.when(focused, |row| {
                    row.relative().child(kit::results::keep_clear())
                })
            };
            let words = line.unwrap_or(&def.name);
            let name = title(words).min_w_0();
            if measure::value_in_heading(window, words, &widths, gap, room, aside, width) {
                let name = if actions.is_none() {
                    name.when_some(name_width, |name, width| name.w(width))
                } else {
                    name.flex_1()
                };
                let head = row()
                    .gap(XS)
                    .child(name)
                    .child(value)
                    .children(history.take().map(|tools| tools.ml_auto()));
                let line = kit::v_flex()
                    .gap(XS)
                    .child(head)
                    .children(actions.map(|buttons| buttons.w_full()))
                    .children(problem);
                let line = line.when(grouped, |line| line.pl(XS).pb(XS));
                block = block.child(keep_clear(line));
                continue;
            }
            // The number stands beside its buttons. Long buttons go under the name with it.
            let controls = kit::flex_row()
                .items_start()
                .max_w_full()
                .gap(XS)
                .children(actions.map(|buttons| buttons.min_w_0()))
                .child(value);
            let words = kit::wrapping_row()
                .gap(XS)
                .child(name.flex_grow(1.0))
                .child(controls)
                .children(problem);
            let line_row = if grouped {
                words.pl(XS).pb(XS)
            } else {
                row()
                    .items_start()
                    .child(words.flex_1().min_w_0())
                    .children(history.take())
            };
            block = block.child(keep_clear(line_row));
        }
        block
    }

    fn value(
        &self,
        key: &str,
        def: &Definition,
        line: Option<&str>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> (AnyElement, Pixels, Option<kit::Message>) {
        let id = name_id(format!("trackers-value-{key}-{}", line.unwrap_or("")));
        let name = match line {
            Some(line) => format!("Set value: {} · {line}", def.name),
            None => format!("Set value: {}", def.name),
        };
        let this = TrackerLine {
            tracker: key.to_owned(),
            line: line.map(str::to_owned),
        };
        let number = self.trackers.state.value(&self.trackers.rules, key, line);
        let goal = def.goal.map(|goal| format!("/ {goal}"));
        // A second press must still hit the same action when the value gains a digit.
        let width = {
            let largest = def
                .goal
                .unwrap_or_default()
                .unsigned_abs()
                .max(number.unsigned_abs());
            let digits = largest.to_string().len().max(3);
            let suffix = goal.as_ref().map_or(px(0.), |goal| {
                XS + kit::measure::width(window, Type::Small, goal)
            });
            kit::measure::digit_width(window, Type::NumeralLarge) * digits as f32
                + kit::measure::width(window, Type::NumeralLarge, "\u{2212}")
                + suffix
                + kit::measure::icon_width(window, Type::Body, icons::EDIT)
                + XS
                + FOCUS_WIDTH * 2.
        };
        let asking = self.asking;
        if let Some(ask) =
            asking.filter(|ask| matches!(&ask.asked, Asked::Value(line) if *line == this))
        {
            let field = number_field(id, ask, cx)
                .focus_selected(self.focus_field)
                .placeholder("Set value")
                .name(name);
            let problem = ask.warning().map(|why| {
                let current = crate::design::whole(number);
                let words = match ask.entered() {
                    Some(typed) => format!("Could not set “{typed}”. Current value · {current}"),
                    None => format!("The value is empty. Current value · {current}"),
                };
                let mut message = warning(words);
                if ask.retry_after_read() {
                    message = message
                        .detail(kit::secondary_text(
                            "Trackers.md is readable again. Press Enter to retry.",
                        ))
                        .detail(kit::secondary_text("Earlier error"));
                }
                message.detail(kit::secondary_text(why.to_owned()))
            });
            return (
                number_slot(window, field, width, ask, self.focus_field).into_any_element(),
                width,
                problem,
            );
        }
        let c = colors();
        let shown = crate::design::whole(number);
        let description = goal
            .as_ref()
            .map_or_else(|| shown.clone(), |goal| format!("{shown} {goal}"));
        let button = kit::h_flex()
            .id(id.clone())
            .flex_none()
            .h(CONTROL_HEIGHT)
            .min_w(width)
            .justify_end()
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|button| button.bg(c.hover))
            .aria_description(description.clone())
            .with_tooltip(format!("{name} · {description}"))
            .child(kit::text(Type::NumeralLarge, c.text, shown))
            .children(goal.map(|goal| kit::secondary_text(goal).pl(XS)))
            .child(kit::icon(icons::EDIT, Type::Body, c.muted).ml(XS))
            .on_click(kit::clicked(cx, move |root| {
                root.app.trackers.ask_value(this.clone(), number, &HERE)
            }));
        let button = kit::named_target(button, gpui::Role::Button, name);
        let button = kit::target(button, kit::button::element_name(&id));
        let focus = Some(self.state.stop(&id, window, cx));
        (
            kit::focus::stop(button, id, focus, kit::focus::Ring::Edge).into_any_element(),
            width,
            None,
        )
    }

    fn actions(
        &self,
        key: &str,
        line: Option<&str>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> (Vec<AnyElement>, Vec<Pixels>, bool) {
        let mut focused = false;
        let one = |action: &crate::trackers::view::QuickAction| {
            let reference = action.reference.clone();
            // By its name: a sync can change the order, and the keyboard comes back to this id.
            let (line, label) = (line.unwrap_or(""), &reference.label);
            let id = name_id(format!("trackers-action-{key}-{line}-{label}"));
            let mut label = reference.label.clone();
            if action.asks {
                label.push('…');
            }
            let width = action.asks.then(|| measure::amount_slot(window, &label));
            if let Some(ask) = self
                .asking
                .filter(|ask| matches!(&ask.asked, Asked::Amount(asked) if *asked == reference))
            {
                let field = number_field(id, ask, cx).focus(self.focus_field);
                let width = width.unwrap_or_default();
                let words = &reference.label;
                let amount = amount_in_place(window, words, field, width, ask, self.focus_field);
                return (amount, width);
            }
            let focus = self.state.stop(&id, window, cx);
            focused |= focus.is_focused(window);
            let hint = format!("{label} · {}", action.effects);
            let button = if line.is_empty() {
                kit::Button::secondary(id, label).density(Density::Read)
            } else {
                kit::Button::quiet(id, label).small()
            };
            let button = button
                .compact()
                .suffix(action.suffix.clone())
                .hint(hint)
                .hint_beside_pane()
                .track(&focus)
                .name(action.button_name())
                .on_click(kit::clicked(cx, move |root| {
                    root.pages.trackers.hold.pressed.set(true);
                    root.app.trackers.press_quick(&reference, &HERE)
                }));
            let measured = width.unwrap_or_else(|| button.width(window));
            (quick_button(button, width), measured)
        };
        let (buttons, widths) = self.trackers.actions_of(key, line).map(one).unzip();
        (buttons, widths, focused)
    }
}

fn number_field(id: ElementId, ask: &Asking, cx: &Context<SplatRoot>) -> kit::TextField {
    let owner = ask.asked.clone();
    let end = |enter| {
        let id = id.clone();
        kit::on_act(cx, move |root| {
            root.pages.trackers.hold.pressed.set(enter);
            root.app.trackers.end_asking(&HERE, enter);
            if root.app.trackers.asking(&HERE).is_none() {
                form::focus(root, id.clone());
            }
        })
    };
    kit::TextField::new(id.clone(), ask.typed.clone())
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.trackers.set_typed(&HERE, words)
        }))
        .on_enter(end(true))
        .on_escape(end(false))
        .on_blur(kit::on_window_act(cx, move |root, window, cx| {
            if window.is_window_active()
                && root
                    .app
                    .trackers
                    .asking(&HERE)
                    .is_some_and(|ask| ask.asked == owner)
            {
                if matches!(owner, Asked::Value(_)) && root.ctx.get(crate::gui::PRESSED).is_some() {
                    root.app.trackers.defer_blur(&HERE);
                } else {
                    keep_place(root).blur_asking(&HERE);
                    cx.notify();
                }
            }
        }))
}

pub(crate) fn release(root: &mut SplatRoot) {
    if root
        .app
        .trackers
        .asking(&HERE)
        .is_some_and(Asking::releasing)
    {
        keep_place(root).blur_asking(&HERE);
    }
}
