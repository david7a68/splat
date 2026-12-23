//! The live header: the turn, the round and the fight's actions; under them what needs the DM,
//! the turn's reminders, who is next, Undo and Redo. The strip and Setup share its parts.
use super::{measure, on_run};
use crate::encounter_run::{Panel, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
};
use splat_party::combat_sync::SyncState;
use theme::{Density, Type, TypeExt, colors};

pub(crate) fn turn_reminder(
    id: impl Into<gpui::ElementId>,
    (words, count, full): (String, String, String),
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    let id = id.into();
    let button = |words: String| {
        kit::Button::quiet(id.clone(), words)
            .density(Density::Read)
            .icon(icons::PIN)
            .name(full.clone())
            .hint(full.clone())
    };
    let mut trigger = button(words);
    if trigger.width(window) > room {
        let many = if count == "1" { "" } else { "s" };
        trigger = button(format!("{count} reminder{many}"));
    }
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
                super::review(root, Run::review_error);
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
    let signed_out = run.sync_needs_sign_in() && !run.party_sync_off();
    let state = if run.first_sync_in(SyncState::Conflict).is_some() {
        None
    } else if stopped {
        Some((icons::OFFLINE, "Signed out of D&D Beyond", offline))
    } else if signed_out {
        Some((icons::OFFLINE, "Sync on · Not connected", offline))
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
        None => review_link(run, "run-review-sync", room, window, cx)?,
    };
    let connect = (stopped || signed_out).then(|| {
        kit::Button::quiet("run-connect-to-sync", "Connect D&D Beyond")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.app.open_sign_in()
            }))
    });
    Some(
        kit::h_flex()
            .flex_wrap()
            .gap(theme::S)
            .child(line)
            .children(connect),
    )
}

pub(super) fn path(
    run: &Run,
    reader: Option<&splat_party::party_sync::Reader>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let back = kit::Button::quiet("run-view-encounters", "View encounters")
        .density(Density::Scan)
        .hint("View encounters and keep this fight open")
        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
            root.show_page(crate::Page::Encounters, cx);
        }));
    let name = kit::text::one_line(Type::Small, colors().muted, run.name.clone());
    let rolls = reader
        .filter(|reader| reader.signed_in())
        .map(|reader| crate::gui::live_rolls::space(reader, cx));
    kit::button::inset_toolbar(back)
        .flex_none()
        .flex_wrap()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(super::cut("run-encounter", name, run.name.clone())),
        )
        .children(rolls)
        .child(super::save_status(run))
        .child(super::panel::fight_tabs(run, cx))
}

pub(super) fn actions(
    run: &Run,
    end: Option<kit::Button>,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let short = width < px(500.0);
    let label = if short { "Add" } else { "Add to fight" };
    let add = kit::Button::quiet("run-add-to-fight", label)
        .name("Add to fight")
        .opens_form()
        .icon(icons::ADD)
        .hint("Add an encounter group or a creature (Ctrl+G)")
        .density(Density::Read)
        .selected(run.page.panel == Panel::Groups && !run.page.hide_panel)
        .on_click(cx.listener(|root: &mut SplatRoot, _, window, cx| {
            super::arrivals::open(root, window, cx);
        }));
    kit::button::toolbar(super::footer::close_button(run, cx))
        .flex_wrap()
        .gap(theme::XS)
        .children(end)
        .child(add)
        .children(super::footer::sync_party(run, cx))
}

pub(super) fn live(
    run: &Run,
    reader: &splat_party::party_sync::Reader,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let no_turns = run.state().no_turns();
    let scale = theme::RUN_REGULAR;
    let round = format!("Round {}", run.state().round);
    let size = px(scale.stat);
    let mut next = kit::Button::primary("run-next-turn", "Next turn")
        .icon(icons::NEXT)
        .density(Density::Glance)
        .blocked(no_turns);
    if !run.page.lookup_open && width >= px(theme::RUN_COMPACT.max_width) {
        next = next.key("Ctrl+Enter");
    }
    let room = width
        - next.width(window)
        - measure::width_at(window, Type::Round, size, &round)
        - theme::L * 2.0;
    let turn = match run.current().and_then(|at| run.rows().get(at)) {
        Some(p) => {
            let name = p.shown_name();
            let whole = format!("{name}\u{2019}s turn");
            let fits = |at: &Pixels| measure::width_at(window, Type::Title, *at, &whole) <= room;
            let whole_at = [px(scale.hp), size].into_iter().find(fits);
            let size = whole_at.unwrap_or(size);
            let cut = || measure::fit_name_at(window, Type::Title, size, &name, room);
            let words = whole_at.map_or_else(cut, |_| whole.clone());
            let heading = div()
                .id("run-turn-name")
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .ty(Type::Title)
                .text_size(size)
                .text_color(c.text)
                .child(words.clone());
            kit::target(heading, format!("Turn heading: {words}"))
                .with_tooltip(whole)
                .into_any_element()
        }
        None => div()
            .flex_1()
            .min_w_0()
            .child(kit::body_text(
                no_turns.unwrap_or("Choose Next turn to go on."),
            ))
            .into_any_element(),
    };
    let next = next.on_click(cx.listener(
        |root: &mut SplatRoot, event: &gpui::ClickEvent, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                if event.click_count() > 1 && run.page.started_by_click {
                    return;
                }
                run.page.started_by_click = false;
                run.next_turn();
                cx.notify();
            }
        },
    ));
    let first = kit::h_flex()
        .gap(theme::L)
        .min_h(px((scale.hp * 1.6).max(36.0)))
        .child(turn)
        .child(
            div()
                .flex_none()
                .ty(Type::Round)
                .text_size(size)
                .line_height(size * 1.25)
                .text_color(c.text)
                .child(round),
        )
        .child(next);
    let end = kit::Button::quiet("run-end", "End fight…")
        .density(Density::Read)
        .on_click(on_run(cx, Run::ask_end));
    kit::v_flex()
        .flex_none()
        .child(path(run, Some(reader), cx))
        .child(first)
        .child(kit::gap(px(2.0)))
        .child(actions(run, Some(end), width, cx))
        .child(notices(run, width, window, cx))
        .child(kit::gap(px(2.0)))
        .child(kit::rule())
}

/// The colour of `Run::next_words`: only a turn that comes has the turn's.
pub(super) fn next_ink(run: &Run) -> gpui::Hsla {
    let c = colors();
    match run.state().no_turns() {
        Some(_) => c.text,
        None => c.turn.next,
    }
}

/// Undo keeps this place and width, whatever stands beside it.
const UNDO: Pixels = px(300.0);

fn notices(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let undo = UNDO.min(width * 0.6);
    let room = width - undo - kit::IconButton::SIZE - theme::S - theme::L;
    let reminder = run
        .turn_reminders()
        .map(|words| turn_reminder("run-turn-reminders", words, room, window));
    let stops = run.state().no_turns();
    let ty = match width >= px(super::roster::WIDE) {
        true => Type::Body,
        false => Type::Small,
    };
    // With no current turn, the heading says why.
    let next = run
        .next_words()
        .filter(|_| run.current().is_some() || stops.is_none());
    // Why no turn comes is a long line. It stands with the notices.
    let (next, reason) = match stops {
        Some(_) => (None, next),
        None => (next, None),
    };
    let next = next.map(|words| {
        let line = kit::text::one_line(ty, next_ink(run), words.clone());
        super::cut("run-next-up", line, words)
    });
    let reason = reason.map(|words| {
        let whole = kit::text(Type::Small, next_ink(run), words.clone()).min_w_0();
        kit::target(whole, words)
    });
    let left = kit::h_flex()
        .flex_wrap()
        .gap_x(theme::S)
        .flex_1()
        .min_w_0()
        .min_h(Density::Read.control())
        .children(reminder)
        .children(next);
    let steps = kit::h_flex()
        .items_start()
        .gap(theme::L)
        .child(left)
        .child(history(run, Density::Read, Some((undo, window)), cx).flex_none());
    let recording = run.recording_notice.map(|whole| {
        let status = kit::Status::new(icons::WARN, "Recording silence", c.result.warning);
        let status = div()
            .id("run-recording-silence")
            .flex_none()
            .child(kit::status(&status));
        status.with_tooltip(whole)
    });
    let alert = sync_alert(run, width - theme::ICON_SLOT - theme::XL, window, cx);
    let alerts = (recording.is_some() || alert.is_some()).then(|| {
        let line = kit::h_flex().flex_wrap().gap_x(theme::S);
        line.children(recording).children(alert)
    });
    kit::v_flex().child(steps).children(reason).children(alerts)
}

/// Undo and Redo. With a width, Undo keeps it, and cuts its words before the creature.
pub(super) fn history(
    run: &Run,
    density: Density,
    width: Option<(Pixels, &Window)>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let running = super::is_running(run);
    let label = run.undo_label();
    let shown = width.map(|(width, window)| {
        let whole = kit::Button::secondary("run-undo", label.clone());
        let around = kit::undo_button(whole, |_, _| ()).width(window)
            - measure::width(window, Type::Body, &label);
        measure::fit_step(window, label.clone(), run.undo_short(), width - around)
    });
    let button = kit::Button::secondary("run-undo", shown.unwrap_or_else(|| label.clone()))
        .name(label.clone())
        .density(density)
        .hint(if running && run.next_action(false).is_some() {
            format!("{label} (Ctrl+Z)")
        } else {
            label
        });
    let undo = kit::undo_button(
        button,
        super::on_run_plain(cx, move |run| {
            run.undo();
            if running {
                run.follow_with_keyboard();
            } else {
                run.page.return_to_side();
            }
        }),
    )
    .blocked(run.last_step().is_none().then_some("Nothing to undo."));
    let undo = match width {
        Some((width, _)) => div().w(width).child(undo.full_width()).into_any_element(),
        None => undo.fit().into_any_element(),
    };
    let redo = run.redo_label();
    let name = redo.clone().unwrap_or_else(|| "Redo".to_owned());
    let redo = kit::IconButton::new("run-redo", icons::REDO, name.clone())
        .density(density)
        .blocked(redo.is_none().then_some("Undo a step to redo it."))
        .hint(if running && run.next_action(true).is_some() {
            format!("{name} (Ctrl+Shift+Z)")
        } else {
            name
        })
        .on_click(on_run(cx, |run| {
            run.redo();
            if !run.ended() {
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
