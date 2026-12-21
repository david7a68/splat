//! Trackers, a view of Lookup: the Due notices, each tracker with its values and actions, and the
//! coming day marks.
pub(crate) mod history;
pub(crate) mod measure;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::Tone;
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, FOCUS_WIDTH, L, M, RADIUS_CONTROL, S, Type, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::trackers::ledger::NoticeRef;
use crate::trackers::view::{
    Asked, AskedIn, Asking, DueRow, HOUSE_RULE_HELP, MAKE_HOUSE_RULE, RULES_ROUTE, TrackerLine,
    line_actions, notice_id,
};
use crate::trackers::{Dated, Definition, Trackers};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::collections::HashSet;

const HERE: AskedIn = AskedIn::Trackers;

#[derive(Default)]
pub struct State {
    /// The notice that the next frame shows and focuses.
    jump: Option<NoticeRef>,
    more_folded: bool,
    find: String,
    focus_find: bool,
    scroll: ScrollHandle,
    history: history::State,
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

fn number_slot(window: &Window, field: kit::TextField, width: Pixels, focus: bool) -> gpui::Div {
    div()
        .flex_none()
        .w(width)
        .h(CONTROL_HEIGHT)
        .child(
            field
                .trailing(kit::secondary_text("Enter"))
                .tight()
                .width(width),
        )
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
    invalid: bool,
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
                .child(number_slot(window, field, field_width, focus)),
        )
        .children(invalid.then(number_help))
        .into_any_element()
}

fn number_help() -> impl IntoElement {
    warning("Type a whole number. Enter applies it. Escape cancels.")
}

fn warning(words: impl Into<gpui::SharedString>) -> kit::Message {
    kit::Message::new(Tone::Warning, words).small()
}

/// Show Trackers, at `notice` when there is one.
pub(crate) fn show(root: &mut SplatRoot, notice: Option<NoticeRef>) {
    if super::screen::request_trackers(root, notice.clone()) {
        return;
    }
    match root.app.lookup.place() {
        crate::lookup::Place::Arranged => return,
        crate::lookup::Place::Tile => super::screen::reveal_lookup(root),
        _ => root.app.notes_give_way(),
    }
    root.app.lookup.show_trackers();
    let state = &mut root.pages.trackers;
    state.jump = notice;
    state.find.clear();
    state.scroll.set_offset(gpui::Point::default());
}

/// Ctrl+T: open Trackers, or go back.
pub(crate) fn toggle(root: &mut SplatRoot) {
    if super::screen::request_trackers(root, None) {
        return;
    }
    match root.app.lookup.place() {
        crate::lookup::Place::Arranged => return,
        crate::lookup::Place::Tile => super::screen::reveal_lookup(root),
        _ => root.app.notes_give_way(),
    }
    root.app.lookup.toggle_trackers();
    root.app.trackers.end_asking(&HERE, false);
    root.pages.trackers.jump = None;
    root.pages.trackers.focus_find = root.app.lookup.on_trackers();
}

/// The words of the Arrange preview.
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

/// The results of the trackers' acts, with their Undo.
pub(crate) fn results(
    root: &SplatRoot,
    scope: &kit::UndoScope,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::acts(
        "trackers-acts",
        scope,
        root.app.trackers.acts.newest_first(),
        cx,
        |root| &mut root.app.trackers,
        |trackers| &mut trackers.acts,
    )
}

/// The whole view. The DM screen's Lookup tile has its own sides, title and no Close.
pub(crate) fn render_view(
    root: &mut SplatRoot,
    tile: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let panel = tile.is_none();
    let back = root.app.lookup.trackers_hold_something().then(|| {
        kit::Button::quiet("trackers-back", "Back")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.lookup.back_from_trackers()
            }))
    });
    let close = kit::IconButton::new("trackers-close", icons::CLOSE, "Close Trackers panel")
        .on_click(kit::clicked(cx, |root| root.app.lookup.close()));
    let titled = panel || back.is_some();
    let title = kit::h_flex()
        .gap(S)
        .min_h(Density::Read.control())
        .children(panel.then(|| kit::text(Type::Heading, colors().text, "Trackers")))
        .children(back)
        .child(div().flex_1())
        .children(panel.then_some(close));
    let search = kit::TextField::search_for(
        "trackers-find",
        root.pages.trackers.find.clone(),
        "Find a tracker",
        "Find a tracker…",
        cx,
        |root, words| {
            words.clone_into(&mut root.pages.trackers.find);
            let scroll = &root.pages.trackers.scroll;
            scroll.set_offset(gpui::Point::default());
        },
    )
    .focus_selected(std::mem::take(&mut root.pages.trackers.focus_find))
    .clearable("trackers-clear-find", "Clear tracker search");
    let lookup = kit::Button::quiet("trackers-lookup", "Lookup")
        .hint("Search Lookup (Ctrl+K)")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| root.app.lookup.take_keyboard()));
    let search = kit::h_flex()
        .gap(XS)
        .child(div().min_w_0().flex_1().child(search))
        .child(lookup);
    let sides = if panel { M } else { px(0.0) };
    kit::v_flex()
        .size_full()
        .when(panel, |view| view.pt(M))
        .child(
            kit::v_flex()
                .gap(S)
                .px(sides)
                .pb(S)
                .children(titled.then_some(title))
                .child(search),
        )
        .child(kit::rule())
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(render_body(root, sides, window, cx)),
        )
        .into_any_element()
}

fn render_body(
    root: &mut SplatRoot,
    sides: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let footer = footer(root, window, cx);
    let body = if let Some((title, words, button)) = setup(root, cx) {
        div()
            .pt(S)
            .child(kit::empty_state(icons::BELL, title, words, Some(button)))
            .into_any_element()
    } else {
        body(root, window, cx)
    };
    let scroll = root.pages.trackers.scroll.clone();
    let content = div().px(sides).pb(S).child(body);
    let column = if footer.is_empty() {
        kit::scroll::ruled_column("trackers-scroll", &scroll, content).into_any_element()
    } else {
        kit::scroll::scroll_column_with("trackers-scroll", &scroll, content).into_any_element()
    };
    let footer = kit::panes::message_footer("trackers-scroll", footer);
    kit::v_flex()
        .size_full()
        .child(div().flex_1().min_h_0().child(column))
        .children(footer.map(|footer| footer.px(sides)))
        .into_any_element()
}

/// The next step while no house rule note is in play.
fn setup(
    root: &SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<(&'static str, &'static str, kit::Button)> {
    let app = &root.app;
    if app.campaigns.active_id().is_none() {
        let add = app.campaigns.all().is_empty();
        let label = if add {
            "Go to campaign setup"
        } else {
            app.campaigns.switcher_label()
        };
        let button = kit::Button::secondary("trackers-campaign", label.to_owned()).on_click(
            cx.listener(move |root, _, window, cx| {
                if !add {
                    return kit::menu::open_popup("active-campaign", window, cx);
                }
                root.app.lookup.close();
                if root.app.content_page().is_none() {
                    root.app.campaigns.focus_add();
                    cx.notify();
                } else {
                    root.add_campaign_in_settings(cx);
                }
            }),
        );
        let words = "Open a campaign to use its trackers.";
        return Some(("No campaign open", words, button));
    }
    if app.trackers.in_play() {
        return None;
    }
    if app.encounters.house_rule_notes() == Some(0) {
        let button = kit::Button::secondary("trackers-make-rule", MAKE_HOUSE_RULE)
            .blocked(app.encounters.make_house_rule_blocked())
            .on_click(kit::clicked(cx, |root| {
                root.app.trackers.wants_house_rule_note = true;
            }));
        return Some(("No house rule notes yet", HOUSE_RULE_HELP, button));
    }
    let button = kit::Button::secondary("trackers-rules", RULES_ROUTE)
        .on_click(kit::clicked(cx, |root| {
            root.app.trackers.wants_rules = true
        }));
    let words = "Turn one on to see its trackers here.";
    Some(("No house rules in play", words, button))
}

/// The result of `Make a house rule note`, wherever it was pressed.
pub(crate) fn rule_press(
    root: &mut SplatRoot,
    active: &crate::persistence::Campaign,
    press: crate::design::outcome::Press<crate::encounters::FooterPress>,
    cx: &mut Context<SplatRoot>,
) {
    let SplatRoot { app, ctx, .. } = root;
    if let Some(id) = app
        .encounters
        .run_settings_press(ctx, active, &app.campaigns, press)
    {
        app.library
            .refresh_destination(&active.path, ctx, &app.campaigns);
        app.library.edit_copy(id);
        root.show_page(crate::Page::Library, cx);
    } else if app.encounters.has_made_rule() && app.page != crate::Page::Campaign {
        app.set_campaign_tab(crate::CampaignTab::RunSettings);
        root.show_page(crate::Page::Campaign, cx);
    }
    cx.notify();
}

fn footer(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    // The DM screen shows the results in its own footer.
    let mut footer = if root.app.page == crate::Page::Screen {
        Vec::new()
    } else {
        results(root, &root.pages.lookup.undo_scope(), cx)
    };
    let beside_settings = root.app.page == crate::Page::Campaign
        && root.app.campaign_tab() == crate::CampaignTab::RunSettings;
    if root.app.encounters.has_made_rule()
        && !beside_settings
        && let Some(active) = root.app.campaigns.active_campaign()
    {
        let lines = root.app.encounters.made_rule_lines(&active);
        let press = kit::messages::handler(cx, move |root, press, _, cx| {
            rule_press(root, &active, press, cx);
        });
        footer.extend(super::screen::embedded_results(
            root,
            window,
            cx,
            "trackers-made-rule",
            lines,
            press,
        ));
    }
    footer
}

fn body(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let jump = root.pages.trackers.jump.take();
    let readable = root.app.trackers.fault().is_none();
    let focus_field = readable && root.app.trackers.take_focus_asking(&HERE);
    let back = root.app.lookup.take_tracker_focus();
    let trackers = &root.app.trackers;
    if let Some(fault) = trackers.fault() {
        let mut message = kit::Message::new(Tone::Error, fault);
        if trackers.unreadable.is_some() {
            message = message.action(
                kit::Button::quiet("trackers-read-again", "Try again")
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| root.app.trackers.read_again())),
            );
            if let Some(path) = trackers.ledger_path() {
                message = message.action(kit::OpenFile::Show(path).link("trackers-show-file"));
            }
        }
        return div().pt(S).child(message).into_any_element();
    }
    let rules = &trackers.rules;
    let mut view = View {
        trackers,
        asking: trackers.asking(&HERE),
        focus_field,
        back,
        goal: px(0.0),
    };
    for tracker in &rules.trackers {
        if let Some(goal) = tracker.def.as_ref().ok().and_then(|def| def.goal) {
            let width = measure::width(window, Type::Small, &format!("/ {goal}"));
            view.goal = view.goal.max(width.ceil() + XS);
        }
    }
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
        let heading = kit::group_heading("Due", due.len(), first);
        column = column.child(heading.when(first, |heading| heading.pt(S)));
    }
    for (at, row) in due.iter().enumerate() {
        let jump = jump.as_ref() == Some(&row.notice.id);
        let day = rules.day_marks.iter().find(|day| day.key == row.notice.key);
        column = column
            .children((at > 0).then(|| kit::rule().my(XS)))
            .children(day.map(|day| view.day_heading(day, None, window, cx)))
            .child(due_row(trackers, row, jump, window, cx));
    }
    // A match of the tracker or of an action shows all its lines, else only the lines that match.
    let mut pinned = Vec::new();
    let mut more = Vec::new();
    for tracker in &rules.trackers {
        let (name, pin, lines) = match &tracker.def {
            Ok(def) => {
                let label = |quick: &crate::trackers::Quick| matches(&quick.label);
                let all = matches(&def.name) || def.quick.iter().any(label);
                let mut lines = def.instances();
                lines.retain(|line| all || line.is_some_and(matches));
                (def.name.clone(), def.pin, lines)
            }
            Err(_) => {
                let (name, pin) =
                    crate::trackers::history::member_name(rules, tracker.note, &tracker.key);
                let lines = if matches(&name) {
                    vec![None]
                } else {
                    Vec::new()
                };
                (name, pin, lines)
            }
        };
        if !lines.is_empty() {
            let list = if pin { &mut pinned } else { &mut more };
            list.push((tracker, name, lines));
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
        column = column.child(kit::secondary_text(crate::design::no_matches("trackers")).pt(S));
    } else if empty && first && !trackers.due_incomplete() {
        column = column.child(kit::body_text("Nothing is due"));
    }
    let fold = !pinned.is_empty() && !more.is_empty() && query.is_empty();
    if fold {
        let first = first && due.is_empty();
        let heading = kit::group_heading("Pinned", 0, first);
        column = column.child(heading.when(first, |heading| heading.pt(S)));
    }
    for (tracker, name, lines) in &pinned {
        column = column.child(view.tracker(tracker, name, lines, window, cx));
    }
    let folded = fold && root.pages.trackers.more_folded;
    if fold {
        column = column.child(focused_heading(
            "trackers-more".into(),
            "More trackers",
            more.len(),
            !folded,
            None,
            kit::clicked(cx, |root| root.pages.trackers.more_folded ^= true),
        ));
    }
    for (tracker, name, lines) in more.iter().filter(|_| !folded) {
        column = column.child(view.tracker(tracker, name, lines, window, cx));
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
                .child(kit::button::line([open_note("empty", *note, None, cx)])),
        );
    }
    // A bad definition of a tracker has its own line beside its name.
    let inline: HashSet<_> = rules
        .trackers
        .iter()
        .filter_map(|tracker| {
            let error = tracker.def.as_ref().err()?;
            let (name, _) =
                crate::trackers::history::member_name(rules, tracker.note, &tracker.key);
            Some((Some(tracker.note), format!("{name}: {error}")))
        })
        .collect();
    for (at, problem) in trackers.problems.iter().enumerate() {
        if inline.contains(problem) {
            continue;
        }
        let mut message = warning(problem.1.clone());
        if let Some(note) = problem.0
            && rules.trackers.iter().any(|tracker| tracker.note == note)
        {
            message = message.action(open_note(&format!("problem-{at}"), note, None, cx));
        }
        column = column.child(div().pt(XS).child(message));
    }
    column.into_any_element()
}

/// A folded section's heading: a press opens or closes it.
fn focused_heading(
    id: ElementId,
    title: &str,
    count: usize,
    open: bool,
    focus: Option<gpui::FocusHandle>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let label = kit::text::group_label(title.to_owned(), count);
    let heading = kit::fold::compact_header(id.clone(), title.to_owned().into(), open, label)
        .mt(L)
        .min_h(Density::Read.control())
        .cursor_pointer()
        .hover(|s| s.bg(colors().hover))
        .on_click(on_click);
    kit::focus::stop(heading, id, focus, kit::focus::Ring::Border)
}

/// One notice: its words, its rolls with their results, its proposed changes, then Done.
fn due_row(
    trackers: &Trackers,
    row: &DueRow,
    jump: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let id = |part: &str| name_id(format!("trackers-due-{}-{part}", notice_id(&row.notice.id)));
    // A jump gives the keyboard to the first control that can act.
    let mut first = jump;
    let mut stop = |id: &ElementId, acts: bool, cx: &mut gpui::App| {
        let focus = kit::focus::own_stop(id, window, cx);
        if acts && std::mem::take(&mut first) {
            window.focus(&focus, cx);
        }
        focus
    };
    let words = kit::body_text(row.under_heading.as_ref().unwrap_or(&row.words).clone());
    let results = |lines: &[String]| {
        let lines = lines.iter().cloned().map(kit::body_text);
        kit::v_flex().pl(L).children(lines)
    };
    let mut block = kit::v_flex().gap(XS).pb(XS);
    for (slot, roll) in row.rolls.iter().enumerate() {
        let roll_id = id(&format!("roll-{slot}"));
        let focus = stop(&roll_id, roll.blocked.is_none(), cx);
        let typed = trackers.typed_roll(&roll.key).to_owned();
        let submit = |automatic| {
            let (notice, roll) = (row.notice.clone(), roll.clone());
            move |root: &mut SplatRoot| root.app.trackers.roll(&notice, &roll, automatic, &HERE)
        };
        let button = kit::Button::quiet(roll_id, kit::field::roll_label(&typed, &roll.label))
            .focus_handle(&focus)
            .fit()
            .icon(icons::DICE)
            .density(Density::Read)
            .blocked(roll.blocked)
            .on_click(kit::clicked(cx, submit(true)));
        let mut controls = kit::button::inset_toolbar(button).flex_wrap();
        let warned = roll.warning(&typed).map(warning);
        if let Some(reason) = roll.blocked {
            controls = controls.child(kit::secondary_text(reason));
        } else {
            let (edited, cleared) = (roll.key.clone(), roll.key.clone());
            let label = roll.label.strip_prefix("Roll ").unwrap_or(&roll.label);
            let field = kit::field::roll(id(&format!("enter-{}", roll.key.1)), typed, label)
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    root.app.trackers.type_roll(&edited, words);
                }))
                .on_escape(kit::on_act(cx, move |root| {
                    root.app.trackers.type_roll(&cleared, "")
                }))
                .on_enter(kit::on_act(cx, submit(false)));
            controls = controls.child(field);
        }
        block = block
            .child(controls)
            .children(warned)
            .children(roll.notes.iter().cloned().map(kit::secondary_text))
            .children((!roll.results.is_empty()).then(|| results(&roll.results)));
    }
    if !row.other_results.is_empty() {
        block = block.child(results(&row.other_results));
    }
    for (slot, (words, tick)) in row.checks.iter().enumerate() {
        let on = trackers.ticked(tick);
        let check = id(&format!("check-{slot}"));
        let focus = stop(&check, true, cx);
        let tick = tick.clone();
        let checkbox = kit::Checkbox::new(check, words.clone(), on)
            .focus_handle(&focus)
            .on_click(kit::clicked(cx, move |root| {
                root.app.trackers.set_ticked(&tick, !on)
            }));
        block = block.child(checkbox);
    }
    let done = id("done");
    let focus = stop(&done, true, cx);
    let notice = row.notice.clone();
    let ticks: Vec<_> = row.checks.iter().map(|(_, tick)| tick.clone()).collect();
    let done = kit::Button::quiet(done, row.finish.clone())
        .focus_handle(&focus)
        .name(format!("Done: {}", row.short))
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            root.app.trackers.press_done(&notice, &ticks, &HERE)
        }));
    let mut finish = kit::flex_row()
        .flex_none()
        .items_center()
        .gap(XS)
        .child(done)
        .children(jump.then(|| kit::reveal::reveal(kit::reveal::Align::Least)));
    if !row.checks.is_empty() || row.dismiss_series.is_some() {
        let mut menu = kit::MenuButton::more(id("menu"), id("more"), &row.short);
        if !row.checks.is_empty() {
            let notice = row.notice.clone();
            let dismiss = kit::MenuItem::new("Dismiss")
                .detail("End this notice and apply no change.")
                .on_click(kit::clicked(cx, move |root| {
                    root.app.trackers.press_dismiss(&notice, &HERE)
                }));
            menu = menu.item(dismiss);
        }
        if let Some(label) = &row.dismiss_series {
            let notice = row.notice.clone();
            let all = kit::MenuItem::new(label.clone()).on_click(kit::clicked(cx, move |root| {
                root.app.trackers.dismiss_all(&notice, &HERE)
            }));
            menu = menu.item(all);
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

fn open_note(
    id: &str,
    note: uuid::Uuid,
    member: Option<String>,
    cx: &Context<SplatRoot>,
) -> kit::Button {
    kit::Button::quiet(name_id(format!("trackers-note-{note}-{id}")), "Open note")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| match &member {
            Some(key) => root.app.lookup.open_tracker_history(note, key.clone()),
            None => root.app.lookup.open_id(note),
        }))
}

/// What the rows of one frame read.
struct View<'a> {
    trackers: &'a Trackers,
    asking: Option<&'a Asking>,
    focus_field: bool,
    /// The member whose history the DM comes back from.
    back: Option<(uuid::Uuid, String)>,
    /// The width of the widest goal, so the numbers share one right edge.
    goal: Pixels,
}

impl View<'_> {
    fn history_button(
        &self,
        name: &str,
        note: uuid::Uuid,
        key: &str,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let id = name_id(format!("trackers-history-{note}-{key}"));
        let focus = kit::focus::own_stop(&id, window, cx);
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
            .track(&focus)
            .on_click(kit::clicked(cx, move |root| {
                root.app.lookup.open_tracker_history(note, member.clone());
            }));
        div()
            .flex_none()
            .child(button)
            .children(back.then(|| kit::reveal::reveal(kit::reveal::Align::Top)))
    }

    fn day_heading(
        &self,
        day: &Dated,
        status: Option<String>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let title = self.trackers.rules.day_title(&day.key).to_owned();
        let history = self.history_button(&title, day.note, &day.key, window, cx);
        let words = kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::text(Type::Strong, colors().text, title))
            .children(status.map(kit::secondary_text));
        kit::h_flex().gap(S).child(words).child(history)
    }

    /// A tracker: its name, then each line with its value and its actions.
    fn tracker(
        &self,
        tracker: &crate::trackers::Tracker,
        name: &str,
        lines: &[Option<&str>],
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> gpui::Div {
        let (note, key) = (tracker.note, &tracker.key);
        let title = |name: &str| kit::text(Type::Strong, colors().text, name.to_owned());
        let def = match &tracker.def {
            Ok(def) => def,
            Err(error) => {
                let open = open_note(key, note, Some(key.clone()), cx);
                let fault = warning(error.clone()).action(open);
                return kit::v_flex().pb(S).child(title(name)).child(fault);
            }
        };
        let mut history = Some(self.history_button(name, note, key, window, cx));
        let mut block = kit::v_flex().pb(S);
        let grouped = !def.per.is_empty();
        let row = || kit::h_flex().gap(S).min_h(Density::Read.control());
        if grouped {
            let name = title(name).flex_1().min_w_0();
            block = block.child(row().child(name).children(history.take()));
        }
        let indent = if grouped { L } else { px(0.0) };
        for line in lines {
            let value = self.value(key, def, *line, window, cx);
            let line_row = row()
                .pl(indent)
                .child(title(line.unwrap_or(&def.name)).flex_1().min_w_0())
                .child(value)
                .child(match history.take() {
                    Some(history) => history,
                    None => div().flex_none().w(Density::Read.control()),
                });
            let wrong = self.asking.is_some_and(|ask| {
                ask.invalid && matches!(&ask.asked, Asked::Value(at) if at.tracker == *key && at.line.as_deref() == *line)
            });
            block = block.child(line_row).children(wrong.then(number_help));
            if !def.quick.is_empty() {
                block = block.child(
                    kit::wrapping_row()
                        .items_start()
                        .pl(indent)
                        .pb(XS)
                        .gap_x(S)
                        .gap_y(XS)
                        .children(self.actions(key, def, *line, window, cx)),
                );
            }
        }
        block
    }

    /// The value is a button: a press opens its field in its place.
    fn value(
        &self,
        key: &str,
        def: &Definition,
        line: Option<&str>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let id = name_id(format!("trackers-value-{key}-{}", line.unwrap_or("")));
        let name = match line {
            Some(line) => format!("Set value: {} · {line}", def.name),
            None => format!("Set value: {}", def.name),
        };
        let this = TrackerLine {
            tracker: key.to_owned(),
            line: line.map(str::to_owned),
        };
        let width = measure::amount_width(window);
        let asking = self.asking;
        if let Some(ask) =
            asking.filter(|ask| matches!(&ask.asked, Asked::Value(line) if *line == this))
        {
            let field = number_field(id, ask, cx)
                .focus_selected(self.focus_field)
                .placeholder("Set value")
                .name(name);
            return number_slot(window, field, width, self.focus_field).into_any_element();
        }
        let c = colors();
        let number = self.trackers.state.value(&self.trackers.rules, key, line);
        let description = def
            .goal
            .map_or_else(|| number.to_string(), |goal| format!("{number} / {goal}"));
        let goal = def.goal.map(|goal| format!("/ {goal}"));
        let button = kit::h_flex()
            .id(id.clone())
            .flex_none()
            .h(CONTROL_HEIGHT)
            .min_w(width)
            .justify_end()
            .px(XS - FOCUS_WIDTH)
            .border(FOCUS_WIDTH)
            .border_color(gpui::transparent_black())
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|button| button.bg(c.hover))
            .aria_description(description.clone())
            .tooltip(kit::tooltip::tip(format!("{name} · {description}").into()))
            .child(kit::text(Type::Numeral, c.text, number.to_string()))
            .child(
                div()
                    .w(self.goal)
                    .children(goal.map(|goal| kit::secondary_text(goal).pl(XS))),
            )
            .child(kit::icon(icons::EDIT, Type::Body, c.muted).ml(XS))
            .on_click(kit::clicked(cx, move |root| {
                root.app.trackers.ask_value(this.clone(), number, &HERE)
            }));
        let button = kit::named_target(button, gpui::Role::Button, name);
        let button = kit::target(button, kit::button::element_name(&id));
        kit::focus::stop(button, id, None, kit::focus::Ring::Edge).into_any_element()
    }

    fn actions(
        &self,
        key: &str,
        def: &Definition,
        line: Option<&str>,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> Vec<AnyElement> {
        let actions = line_actions(&self.trackers.rules, key, def, line);
        let one = |(at, action): (usize, crate::trackers::view::QuickAction)| {
            let name = format!("trackers-action-{key}-{}-{at}", line.unwrap_or(""));
            let id = name_id(name);
            let reference = action.reference;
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
                return amount_in_place(window, words, field, width, ask.invalid, self.focus_field);
            }
            let button = kit::Button::secondary(id, label)
                .name(reference.button_words(action.asks))
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.app.trackers.press_quick(&reference, &HERE)
                }));
            let button = match action.effects {
                Some(words) => button.hint(words),
                None => button,
            };
            quick_button(button, width)
        };
        actions.into_iter().enumerate().map(one).collect()
    }
}

fn number_field(id: ElementId, ask: &Asking, cx: &Context<SplatRoot>) -> kit::TextField {
    kit::TextField::new(id, ask.typed.clone())
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.trackers.set_typed(&HERE, words)
        }))
        .on_enter(kit::on_act(cx, |root| {
            root.app.trackers.end_asking(&HERE, true)
        }))
        .on_escape(kit::on_act(cx, |root| {
            root.app.trackers.end_asking(&HERE, false)
        }))
        .on_blur(kit::on_act(cx, |root| root.app.trackers.blur_asking(&HERE)))
}
