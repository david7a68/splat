//! The live header, two rows that keep their height: the turn, who is next, the round and
//! `Next turn`; under them Undo and Redo, what the DM must hear now, and the fight's menu. The
//! strip and Setup share its parts.
use super::{measure, on_run};
use crate::encounter_run::view::Reminders;
use crate::encounter_run::{Panel, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use theme::{Density, RunScale, Type, TypeExt, TypeFace, colors};

fn reminder_button(id: gpui::ElementId, words: String, full: &str) -> kit::Button {
    kit::Button::quiet(id, words)
        .density(Density::Read)
        .icon(icons::PIN)
        .name(full.to_owned())
        .hint(full.to_owned())
}

/// The room that shows all the words, and the room for the number only.
fn reminder_widths(reminders: &Reminders, window: &Window) -> (Pixels, Pixels) {
    let width = |words| {
        let button = reminder_button("run-turn-reminders".into(), words, &reminders.full);
        button.width(window).ceil()
    };
    let number = (reminders.more + 1).to_string();
    (width(reminders.whole.clone()), width(number))
}

pub(crate) fn turn_reminder(
    id: impl Into<gpui::ElementId>,
    reminders: Reminders,
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    let id = id.into();
    let Reminders {
        whole,
        first,
        more,
        full,
    } = reminders;
    let button = |words: String| reminder_button(id.clone(), words, &full);
    // All the words, else the start of the first reminder and how many more there are.
    let around = button(String::new()).width(window);
    let count = (more + 1).to_string();
    let more = match more {
        0 => String::new(),
        more => format!(" +{more}"),
    };
    let free = room - around - measure::width(window, Type::Body, &more);
    let trigger = if button(whole.clone()).width(window) <= room {
        button(whole)
    } else if free >= measure::FEW_LETTERS {
        let first = measure::fit_name(window, Type::Body, &first, free);
        button(format!("{first}{more}"))
    } else {
        button(count)
    };
    kit::MenuButton::popover(
        gpui::ElementId::NamedChild(std::sync::Arc::new(id.clone()), "details".into()),
        trigger,
        div()
            .w(theme::PANEL_MIN_WIDTH)
            .p(theme::S)
            .child(kit::body_text(full)),
    )
}

pub(super) fn review_link(
    run: &Run,
    id: &'static str,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let conflict = run.sync_name(SyncState::Conflict);
    let in_conflict = conflict.is_some();
    let name = conflict.or_else(|| run.sync_name(SyncState::Error))?;
    let (icon, lead, color) = if in_conflict {
        (icons::WARN, "Sync conflict: ", c.sync.conflict)
    } else {
        (icons::ERROR, "Sync error: ", c.result.error)
    };
    let left = room - measure::width(window, Type::Small, lead);
    let shown = measure::fit_name(window, Type::Small, &name, left);
    let status = kit::Status::new(icon, format!("{lead}{shown}"), color);
    let link = kit::status_link(id, status)
        .hint(format!("{lead}{name}"))
        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
            if in_conflict {
                super::review_conflict(root, None);
            } else {
                super::review(root, |run| run.review_error(None));
            }
            root.show_page(crate::Page::Run, cx);
            cx.notify();
        }));
    Some(
        div()
            .flex_none()
            .whitespace_nowrap()
            .child(link)
            .into_any_element(),
    )
}

fn connect(cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("run-connect-to-sync", "Connect D&D Beyond")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
            root.app.open_sign_in()
        }))
}

/// A connected account does not mean that changes reach the players.
pub(super) const COMBAT_SYNC_OFF: &str = "Combat sync off";

pub(super) fn combat_sync_off(run: &Run) -> Option<kit::Status> {
    run.party_sync_off()
        .then(|| kit::Status::new(icons::SYNC_OFF, COMBAT_SYNC_OFF, colors().sync.off))
}

pub(super) fn sync_alert(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let c = colors();
    let stopped = run.sync_stopped();
    let offline = run
        .account_status
        .map_or(c.connection.offline, |status| theme::color(status.color));
    // The rail says it, and the fight's menu connects.
    if run.sync_waits_for_account() && !stopped {
        return None;
    }
    let state = if run.first_sync_in(SyncState::Conflict).is_some() {
        None
    } else if stopped {
        Some((icons::OFFLINE, "Signed out of D&D Beyond", offline))
    } else if !run.stranded_names().is_empty() {
        Some((
            icons::WARN,
            "Changes kept in Splat, not sent",
            c.result.warning,
        ))
    } else {
        None
    };
    let line = match state {
        Some((icon, words, color)) => kit::target(
            div()
                .id("run-sync-alert")
                .flex_none()
                .whitespace_nowrap()
                .child(kit::status(&kit::Status::new(icon, words, color))),
            words,
        )
        .into_any_element(),
        None => match review_link(run, "run-review-sync", room, window, cx) {
            Some(link) => link,
            None if super::is_running(run) => return None, // The HP column says it.
            None => kit::status(&combat_sync_off(run)?).into_any_element(),
        },
    };
    let connect = stopped.then(|| connect(cx));
    Some(
        kit::h_flex()
            .flex_wrap()
            .gap(theme::S)
            .child(line)
            .children(connect),
    )
}

/// The page where the fight started. It stays open there.
fn view_origin(root: &SplatRoot, cx: &Context<SplatRoot>) -> kit::Button {
    let page = root.app.run_origin;
    let words = match page {
        crate::Page::Screen => "View DM screen".to_owned(),
        page => format!("View {}", page.name().to_lowercase()),
    };
    kit::Button::quiet("run-view-origin", words)
        .hint("This fight stays open")
        .on_click(cx.listener(move |root: &mut SplatRoot, _, _, cx| root.show_page(page, cx)))
}

/// The fight and its session: `Bridge Ambush · Session 12`.
fn fight_name(root: &SplatRoot, run: &Run) -> String {
    let parts = [Some(run.name.clone()), session_name(root, run)];
    Vec::from_iter(parts.into_iter().flatten()).join(" · ")
}

fn session_name(root: &SplatRoot, run: &Run) -> Option<String> {
    // A paused fight can go on in a later session. The log now belongs to that one.
    let session = if super::is_running(run) {
        root.app.sessions.run_destination()
    } else {
        root.app.timeline.run_session(run.id())
    }?;
    root.app.sessions.gv_name_of(session)
}

pub(super) fn add_to_fight(run: &Run, cx: &mut Context<SplatRoot>) -> kit::Button {
    let open = run.page.panel == Panel::Groups && !run.page.hide_panel;
    kit::Button::quiet("run-add-to-fight", "Add to fight")
        .opens_form()
        .icon(icons::ADD)
        .when(!open, |button| {
            button.hint("Add an encounter group or a creature (Ctrl+G)")
        })
        .density(Density::Read)
        .blocked(run.ended().then_some("The fight has ended."))
        .selected(open)
        .on_click(cx.listener(|root: &mut SplatRoot, _, window, cx| {
            super::arrivals::open(root, window, cx);
        }))
}

/// Below this width who is next stands under the turn, and `Log` and `Prep` are in the menu.
pub(super) const NARROW: Pixels = px(560.0);
const TURN_ROW: Pixels = px(44.0);

/// Two rows, whatever the fight needs. What waits for the DM stands below the roster.
pub(super) fn live(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    rows: RunScale,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let turn = turn_row(run, width, rows, window, cx);
    head(root, run, turn, width, window, cx)
}

/// The head while no turn runs: the phase and the next act, then one line about the fight.
pub(super) fn at_rest(
    root: &SplatRoot,
    run: &Run,
    (title, about, acts): (String, impl IntoElement, gpui::Div),
    mut session: Option<AnyElement>,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    // Give the session the longer line so that the initiative message keeps its room.
    let narrow = width < px(theme::RUN_REGULAR.max_width);
    let after = session.take_if(|_| !narrow);
    let title = kit::text::one_line(Type::Title, colors().text, title);
    let title = kit::h_flex()
        .gap(theme::S)
        .min_w_0()
        .child(title)
        .children(after);
    let about = kit::h_flex()
        .h(Type::Small.line_px())
        .gap(theme::S)
        .children(session)
        .child(about);
    // Beside the acts the line keeps the height of the fight's own row. A small list has no room there.
    let (beside, under) = match narrow {
        true => (None, Some(about)),
        false => (Some(about), None),
    };
    let words = kit::v_flex().flex_1().min_w_0().child(title);
    let first = kit::h_flex()
        .gap(theme::L)
        .min_h(TURN_ROW)
        .child(words.children(beside))
        .child(acts.flex_none());
    let first = kit::v_flex().child(first).children(under);
    head(root, run, first, width, window, cx)
}

/// One head for each phase: what the DM looks for first, then the tools of the whole fight.
fn head(
    root: &SplatRoot,
    run: &Run,
    first: gpui::Div,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    kit::v_flex()
        .flex_none()
        .child(first)
        .child(kit::gap(px(2.0)))
        .child(tools(root, run, width, window, cx))
        .child(kit::gap(px(2.0)))
        .child(kit::rule())
}

fn next_turn(run: &Run, key: bool, cx: &mut Context<SplatRoot>) -> kit::Button {
    let button = kit::Button::primary("run-next-turn", "Next turn")
        .no_return()
        .icon(icons::NEXT)
        .density(Density::Glance)
        .blocked(run.state().no_turns())
        .on_click(super::on_run(cx, Run::next_turn));
    match key {
        true => button.key("Ctrl+Enter"),
        false => button,
    }
}

/// The width of the roster decides the button and the height of this line. A change of names
/// or round can shrink the heading, but must never move the button under the pointer.
fn turn_row(
    run: &Run,
    width: Pixels,
    rows: RunScale,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let narrow = width < NARROW;
    let scale = theme::RUN_REGULAR;
    let round = format!("Round {}", run.state().round);
    let round_size = px(scale.stat);
    let new_round = kit::motion::tint(
        "run-round-tint",
        &(run.id(), run.state().round),
        |(id, was)| f32::from(u8::from(*id == run.id() && run.state().round > *was)),
        window,
        cx,
    );
    let button = next_turn(run, width >= px(scale.max_width), cx);
    let around = measure::width_at(window, Type::Round, round_size, &round) + theme::L * 2.0;
    let room = width - around - button.width(window);
    let (next_ty, next_size) = match narrow {
        true => (Type::Body, Type::Body.size_px()),
        false => (Type::Name, px(theme::RUN_COMPACT.name)),
    };
    // Why no turn comes is a long line. It stands below the roster.
    let next = run
        .next_words()
        .filter(|_| run.state().no_turns().is_none());
    let next_width = next.as_ref().map_or(px(0.0), |words| {
        measure::width_at(window, next_ty, next_size, words) + theme::L
    });
    let beside = if narrow { px(0.0) } else { next_width };
    let name = run.current().and_then(|at| run.rows().get(at));
    let name = name.map(|p| p.shown_name()).unwrap_or_default();
    let whole = format!("{name}\u{2019}s turn");
    let title = |size| measure::width_at(window, Type::Title, size, &whole);
    let large = (rows.hp > scale.hp).then_some(rows.hp);
    let fits = large
        .into_iter()
        .chain([scale.hp, scale.name])
        .map(px)
        .find(|size| title(*size) + beside <= room);
    let size = fits.unwrap_or(px(scale.name));
    let heading_line = |size: Pixels| Type::Title.line_px().max(size * 1.2);
    let height = if narrow {
        heading_line(px(scale.hp)) + next_ty.line_px()
    } else {
        TURN_ROW
    };
    let words = match fits {
        Some(_) => whole.clone(),
        None => {
            let room = room - beside.min(room / 3.0);
            measure::fit_name_at(window, Type::Title, size, &name, room)
        }
    };
    let heading = if run.current().is_some() {
        let heading = div()
            .id("run-turn-name")
            .flex_none()
            .whitespace_nowrap()
            .ty(Type::Title)
            .text_size(size)
            .line_height(heading_line(size))
            .text_color(c.text)
            .child(words.clone());
        kit::target(heading, format!("Turn heading: {words}"))
            .with_tooltip(whole)
            .into_any_element()
    } else {
        let stops = run.state().no_turns();
        kit::body_text(stops.unwrap_or("Choose Next turn to go on."))
            .min_w_0()
            .into_any_element()
    };
    let next = next.map(|words| {
        let line = kit::text::one_line(next_ty, next_ink(run), words).text_size(next_size);
        // On the baseline of the turn.
        let down = measure::baseline_at(window, Type::Title, size)
            - measure::baseline_at(window, next_ty, next_size);
        line.relative().top(if narrow { px(0.0) } else { down })
    });
    let names = match narrow {
        true => kit::v_flex(),
        false => kit::h_flex().gap(theme::L),
    };
    kit::h_flex()
        .gap(theme::L)
        .min_h(height)
        .child(names.flex_1().min_w_0().child(heading).children(next))
        .child(kit::target(
            div()
                .flex_none()
                .ty(Type::Round)
                .text_size(round_size)
                .line_height(round_size * 1.25)
                .text_color(c.text)
                .relative()
                .when(new_round > 0.0, |round| {
                    let tint = div().absolute().inset_0().left(-theme::S).right(-theme::S);
                    let tint = tint.rounded(theme::RADIUS_CONTROL);
                    round.child(tint.bg(c.current_row.opacity(0.5 * new_round)))
                })
                .child(round),
            "Round number",
        ))
        .child(button)
}

/// `Undo: 4 damage` is whole, with the start of a name.
const UNDO_LEAST: Pixels = px(194.0);

fn tools(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let narrow = width < NARROW;
    let add = add_to_fight(run, cx);
    let add = match width < px(theme::RUN_REGULAR.max_width) {
        true => add.glyph(icons::ADD),
        false => add,
    };
    let fight = kit::Button::quiet("run-fight", "Fight")
        .name("Fight menu")
        .icon_after(icons::DOWN)
        .density(Density::Read);
    let tabs = (!narrow).then(|| super::panel::fight_tabs(run, cx));
    let tabs_width = tabs.as_ref().map_or(px(0.0), |tabs| tabs.width(window));
    let reader = &root.app.party.reader;
    let rolled = reader.rolls.entries().front().is_some();
    let taken = kit::IconButton::SIZE + fight.width(window) + tabs_width + theme::S * 5.0;
    let free = |add: &kit::Button| width - taken - add.width(window);

    // Share the remaining line with the session. Give the names a little more than
    // half. Measure before a roll can collapse Add so Redo stays under the pointer.
    let undo = (free(&add) * 0.47).clamp(UNDO_LEAST, px(300.0));
    let wide = free(&add) - undo >= px(360.0);
    let add = match rolled && !wide {
        true => add.glyph(icons::ADD),
        false => add,
    };
    let free = free(&add);

    // The slot has what the DM must hear now. Else it has the names, which the menu of the fight has
    // too. A roll always shows, because the DM waits for it. The reminder has the room beside it. That
    // room is the same for each roll, so that the next one moves nothing.
    let reminders = run.turn_reminders();
    let hears = reminders.is_some() || rolled;
    let claim = match rolled {
        true => crate::gui::live_rolls::LEAST + theme::S,
        false => px(0.0),
    };
    let needs = reminders.as_ref().map(|it| reminder_widths(it, window));
    // The total of a roll is never cut. Beside ten reminders or more Undo gives the last pixels.
    let gap = if narrow { theme::XS } else { theme::S };
    let total = crate::gui::live_rolls::total_width(reader, window);
    let undo = match (needs, total) {
        (Some((_, number)), Some(total)) => undo.min(free - number - gap - total),
        _ => undo,
    };
    let slot = (free - undo).max(px(0.0));
    let room = slot - claim;
    let left = match needs {
        Some((whole, _)) if whole <= room => slot - whole - gap,
        Some((_, number)) => slot - room.max(number) - gap,
        None => slot,
    };
    let roll = crate::gui::live_rolls::latest_in(reader, left, window, cx);
    let reminder = reminders.map(|words| {
        div()
            .flex_none()
            .child(turn_reminder("run-turn-reminders", words, room, window))
    });
    // In Setup the title has the name of the fight.
    let (whole, least) = match super::is_running(run) || run.ended() {
        true => (fight_name(root, run), run.name.clone()),
        false => {
            let session = session_name(root, run).unwrap_or_default();
            (session.clone(), session)
        }
    };
    let named = match hears {
        true => wide,
        false => measure::width(window, Type::Small, &least) <= slot,
    };
    let named = named.then(|| kit::text::one_line(Type::Small, colors().muted, whole).flex_1());
    let slot = kit::h_flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .gap(gap)
        .children(reminder)
        .children(roll)
        .children(named);
    kit::h_flex()
        .gap(theme::S)
        .min_h(Density::Read.control())
        .child(history(run, undo, window, cx).flex_none())
        .child(slot)
        .child(add)
        .child(fight_menu(root, run, fight, narrow, cx))
        .children(tabs)
}

/// The acts of the whole fight, and the way out that keeps it open.
fn fight_menu(
    root: &SplatRoot,
    run: &Run,
    button: kit::Button,
    narrow: bool,
    cx: &mut Context<SplatRoot>,
) -> kit::MenuButton {
    let mut about = vec![fight_name(root, run)];
    about.extend(run.copy_label.clone());
    let mut menu = kit::MenuButton::new("run-fight-menu", button)
        .heading(about.join(" · "))
        .item(view_origin(root, cx).into());
    for panel in [Panel::Log, Panel::Encounter]
        .into_iter()
        .filter(|_| narrow)
    {
        let shown = run.page.panel == panel && !run.page.hide_panel;
        let item = kit::MenuItem::new(super::panel::fight_title(panel)).checked(shown);
        menu = menu.item(item.on_click(on_run(cx, move |run| {
            run.page.show(panel);
            run.page.make_room();
        })));
    }
    let sync = super::footer::sync_party(run, cx);
    let connect = run.sync_waits_for_account().then(|| connect(cx));
    for act in [sync, connect].into_iter().flatten() {
        menu = menu.item(act.into());
    }
    // After the end `Close fight` is the act beside the title.
    if run.ended() {
        return menu;
    }
    let close: kit::MenuItem = super::footer::close_button(run, cx).into();
    menu = menu.item(close.rule_before());
    let end = kit::MenuItem::new("End fight…").on_click(on_run(cx, Run::ask_end));
    match super::is_running(run) {
        true => menu.item(end),
        false => menu,
    }
}

/// The colour of `Run::next_words`: only a turn that comes has the turn's.
pub(super) fn next_ink(run: &Run) -> gpui::Hsla {
    let c = colors();
    match run.state().no_turns() {
        Some(_) => c.text,
        None => c.turn.next,
    }
}

/// What waits for the DM, below the roster: why no turn comes, the recording, and the sync.
pub(super) fn alerts(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let reason = run.state().no_turns().filter(|_| run.current().is_some());
    let reason = reason.map(|words| {
        let whole = kit::text(Type::Small, next_ink(run), words).min_w_0();
        kit::target(whole, words).into_any_element()
    });
    // The end is the DM's word: an enemy can still flee, wake or come.
    let over = run.enemies_are_down().then(|| {
        let words = "All enemies are at 0 HP.";
        let end = kit::Button::quiet("run-enemies-down", "End fight…")
            .density(Density::Read)
            .on_click(on_run(cx, Run::ask_end));
        let words = kit::target(kit::text(Type::Small, colors().text, words), words);
        kit::h_flex()
            .gap(theme::S)
            .child(words)
            .child(end)
            .into_any_element()
    });
    let recording = run.recording_notice.map(|advice| {
        let status = crate::gui::pages::sessions::clip_status(crate::sessions::Clip::Silent);
        kit::wrapping_row()
            .gap_x(theme::S)
            .child(kit::status(&status))
            .child(kit::secondary_text(advice))
            .into_any_element()
    });
    let alert = sync_alert(run, width - theme::ICON_SLOT - theme::XL, window, cx);
    let alert = alert.map(IntoElement::into_any_element);
    [reason, over, recording, alert]
        .into_iter()
        .flatten()
        .collect()
}

/// Undo and Redo. Undo keeps its width, and cuts the name before the act.
fn history(run: &Run, width: Pixels, window: &Window, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let running = super::is_running(run);
    let label = run.undo_label();
    let whole = kit::Button::secondary("run-undo", label.clone()).compact();
    let around = kit::undo_button(whole, |_, _| ()).width(window)
        - measure::width(window, Type::Body, &label);
    let shown = measure::fit_step(window, label.clone(), run.undo_short(), width - around);
    // A frame with nothing to undo looks like an empty field.
    let empty = !run.has_undo();
    let make = match empty {
        true => kit::Button::quiet,
        false => kit::Button::secondary,
    };
    let button = make("run-undo", shown)
        .compact()
        .name(label.clone())
        .density(Density::Read)
        .when(run.ended(), kit::Button::warning_below)
        .hint(if running && run.next_action(false).is_some() {
            format!("{label} (Ctrl+Z)")
        } else {
            label
        });
    let undo = kit::undo_button(
        button,
        super::on_run_plain(cx, move |run| {
            run.undo();
            // The Undo of an end puts the fight in play again.
            if super::is_running(run) {
                run.follow_with_keyboard();
            } else {
                run.page.give_keyboard_back();
            }
        }),
    )
    .blocked(empty.then_some("Nothing to undo."));
    let undo = div().w(width).child(undo.full_width());
    let redo = run.redo_label();
    let name = redo.clone().unwrap_or_else(|| "Redo".to_owned());
    let redo = kit::IconButton::new("run-redo", icons::REDO, name.clone())
        .density(Density::Read)
        .when(run.ended(), kit::Button::warning_below)
        .blocked(redo.is_none().then_some("Undo a step to redo it."))
        .hint(if running && run.next_action(true).is_some() {
            format!("{name} (Ctrl+Shift+Z)")
        } else {
            name
        })
        .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
            let app = &mut root.app;
            if let Some(id) = app.encounters.run().and_then(Run::redo_id) {
                app.take_run_action(id);
            }
            if let Some(run) = app.encounters.run_mut().filter(|run| !run.ended()) {
                run.follow_with_keyboard();
            }
        }));
    kit::h_flex()
        .gap(theme::S)
        .min_w_0()
        .justify_end()
        .child(undo)
        .child(redo)
}
