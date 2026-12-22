//! The live header: the turn, the round and the fight's actions; under them what needs the DM,
//! the turn's reminders, who is next, Undo and Redo. The strip and Setup share its parts.
use super::{measure, on_run};
use crate::encounter_run::{NOBODY_PRESENT, Panel, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, px,
};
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
    kit::Popover::new(
        gpui::ElementId::NamedChild(std::sync::Arc::new(id.clone()), "details".into()),
        trigger,
        div()
            .w(theme::PANEL_MIN_WIDTH)
            .p(theme::S)
            .child(kit::body_text(full)),
    )
}

/// A link to the first sync conflict, else the first sync error, with the name cut to `room`.
pub(super) fn review_link(
    run: &Run,
    id: &'static str,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let strip = run.strip();
    let conflict = strip.conflict.is_some();
    let name = strip.conflict.or(strip.sync_error)?;
    let (icon, lead, color) = if conflict {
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
            if conflict {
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

/// What sync needs from the DM, the most pressing first.
pub(super) fn sync_alert(
    run: &Run,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let c = colors();
    let strip = run.strip();
    let offline = run
        .account_status
        .map_or(c.connection.offline, |status| theme::color(status.color));
    let signed_out = run.sync_needs_sign_in() && !run.party_sync_off();
    let state = if strip.conflict.is_some() {
        None
    } else if strip.sync_stopped {
        Some((icons::OFFLINE, "Signed out of D&D Beyond", offline))
    } else if signed_out {
        Some((icons::OFFLINE, "Sync on · Not connected", offline))
    } else if !strip.unsent.is_empty() {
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
    let connect = (strip.sync_stopped || signed_out).then(|| {
        kit::Button::quiet("run-connect-to-sync", "Connect D&D Beyond")
            .density(Density::Read)
            .on_click(on_run(cx, |run| run.page.wants_sign_in = true))
    });
    Some(
        kit::h_flex()
            .flex_wrap()
            .gap(theme::S)
            .child(line)
            .children(connect),
    )
}

/// The way back, the encounter's name, the save state, and Log and Prep.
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

pub(super) fn add_to_fight(run: &Run, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("run-add-to-fight", "Add to fight")
        .opens_form()
        .icon(icons::ADD)
        .name("Add to fight")
        .hint("Add an encounter group or a creature (Ctrl+G)")
        .density(Density::Read)
        .selected(run.page.panel == Panel::Groups && !run.page.hide_panel)
        .on_click(on_run(cx, Run::show_arrivals))
}

pub(super) fn live(
    run: &Run,
    reader: &splat_party::party_sync::Reader,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let nobody = run.state().nobody_present();
    let scale = theme::RUN_REGULAR;
    let round = format!("Round {}", run.state().round);
    let size = px(scale.stat);
    let mut next = kit::Button::primary("run-next-turn", "Next turn")
        .icon(icons::NEXT)
        .density(Density::Glance)
        .blocked(nobody.then_some(NOBODY_PRESENT));
    if !run.page.lookup_open && width >= px(theme::RUN_COMPACT.max_width) {
        next = next.key("N");
    }
    let room = width
        - next.width(window)
        - measure::width_at(window, Type::Round, size, &round)
        - theme::L * 2.0;
    let turn = match run
        .current()
        .and_then(|at| run.state().participants.get(at))
    {
        Some(p) => {
            let name = p.shown_name();
            let whole = format!("{name}\u{2019}s turn");
            let fits =
                |size, words: &str| measure::width_at(window, Type::Title, size, words) <= room;
            let size = if fits(size, &name) {
                size
            } else {
                px(scale.name)
            };
            let words = if fits(size, &whole) {
                whole.clone()
            } else {
                measure::fit_name_at(window, Type::Title, size, &name, room)
            };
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
            .child(kit::body_text("Choose Mark present from a row menu."))
            .into_any_element(),
    };
    let next = next.on_click(cx.listener(
        |root: &mut SplatRoot, event: &gpui::ClickEvent, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                // The second half of a double click on Start round 1 is not a turn.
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
    let actions = kit::button::line(
        [
            super::footer::close_button(run, cx),
            kit::Button::quiet("run-end", "End fight…")
                .density(Density::Read)
                .on_click(on_run(cx, Run::ask_end)),
            add_to_fight(run, cx),
        ]
        .into_iter()
        .chain(super::footer::sync_party(run, cx)),
    );
    kit::v_flex()
        .flex_none()
        .child(path(run, Some(reader), cx))
        .child(first)
        .child(kit::gap(px(2.0)))
        .child(actions)
        .child(notices(run, width, window, cx))
        .child(kit::gap(px(2.0)))
        .child(kit::rule())
}

fn notices(
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let warning = |id: &'static str, words: &'static str, whole: &'static str| {
        div()
            .id(id)
            .flex_none()
            .child(kit::status(&kit::Status::new(
                icons::WARN,
                words,
                c.result.warning,
            )))
            .with_tooltip(whole)
    };
    let recording = run
        .recording_notice
        .map(|whole| warning("run-recording-silence", "Recording silence", whole));
    let nobody = run.state().nobody_present().then(|| {
        warning(
            "run-nobody-present",
            "No participants are present",
            NOBODY_PRESENT,
        )
    });
    let half = width / 2.0;
    let reminder = run
        .turn_reminders()
        .map(|words| turn_reminder("run-turn-reminders", words, half, window));
    let next = run.strip().next.map(|next| {
        let words = format!("Next: {next}");
        let line = kit::text::one_line(Type::Small, c.turn.next, words.clone());
        super::cut("run-next-up", line, words)
    });
    let left = kit::h_flex()
        .flex_wrap()
        .gap_x(theme::S)
        .flex_1()
        .min_w_0()
        .children(recording)
        .children(nobody)
        .children(sync_alert(
            run,
            width * 0.55 - theme::ICON_SLOT - theme::XL,
            window,
            cx,
        ))
        .children(reminder)
        .children(next);
    kit::h_flex()
        .items_start()
        .gap(theme::L)
        .min_h(Density::Read.control())
        .child(left)
        .child(
            div()
                .max_w(width * 0.45)
                .child(history(run, Density::Read, cx)),
        )
}

/// Undo with the newest step's name, and Redo.
pub(super) fn history(run: &Run, density: Density, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let running = super::is_running(run);
    let label = run.undo_label();
    let button = kit::Button::secondary("run-undo", label.clone())
        .fit()
        .density(density)
        .hint(if running {
            format!("{label} (U)")
        } else {
            label
        });
    let undo = kit::Undo::new(
        &super::page_scope(),
        None,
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
    .fixed_width()
    .blocked((run.step_count() == 0).then(|| run.empty_undo_reason().to_owned()));
    let redo = run.redo_label();
    let name = redo.clone().unwrap_or_else(|| "Redo".to_owned());
    let redo = kit::Button::secondary("run-redo", "Redo")
        .icon(icons::REDO)
        .density(density)
        .blocked(redo.is_none().then_some("Undo a step to redo it."))
        .hint(format!("{name} (Ctrl+Shift+Z)"))
        .name(name)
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
