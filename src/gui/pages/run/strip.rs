//! The run strip above every other page while a run is open: the round, whose turn it is and who is next; Undo, Next turn and Back to fight;
//! and what needs the DM: Not saved, a stopped sync, a sync error or a conflict.
use crate::encounter_run::{NOBODY_PRESENT, Phase};
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::{Page, party};
use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div,
};
use kit::WithTooltip as _;
use theme::{Density, Type, colors};

/// A short reminder (or its count) always keeps the whole list, including its owner.
pub(crate) fn turn_reminder(
    id: impl Into<gpui::ElementId>,
    words: String,
    full: String,
) -> impl IntoElement {
    let c = colors();
    let line = kit::h_flex()
        .id(id.into())
        .gap(theme::XS)
        .min_w_0()
        .child(kit::icon(icons::PIN, Type::Strong, c.result.info))
        .child(kit::text::one_line(Type::Strong, c.text, words))
        .with_tooltip(full.clone());
    kit::named_target(line, gpui::Role::Label, full)
}

/// The strip's Undo scope: the strip is its surface (`kit::undo_key`).
fn strip_scope() -> kit::UndoScope {
    kit::UndoScope::new("run-strip")
}

/// The run strip and both DM screen tiles lead back to the same phase.
pub(crate) fn back_label(run: &crate::encounter_run::Run) -> &'static str {
    match run.state().phase {
        Phase::Setup => "Back to setup",
        Phase::Running => crate::encounters::BACK_TO_FIGHT,
        Phase::Ended { .. } => "Back to results",
    }
}

/// Height reserved above the page and its roll history.
pub(crate) fn strip_height(root: &SplatRoot) -> Option<gpui::Pixels> {
    (root.app.encounters.has_run() && root.app.page != Page::Run)
        .then(|| Density::Glance.control() + theme::S)
}

/// The strip.
pub(crate) fn render_strip(
    root: &mut SplatRoot,
    height: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let strip = run.strip();
    let reminders = run.turn_reminders();
    let back = back_label(run);
    let mut line = strip_scope()
        .surface(div().id("run-strip"))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme::S)
        .w_full()
        .h(height)
        .flex_none()
        .px(theme::M)
        .py(theme::XS)
        .bg(c.current_row)
        .child(
            div()
                .id("run-strip-encounter")
                .min_w_0()
                .child(kit::text::one_line(
                    Type::Heading,
                    c.text,
                    strip.name.clone(),
                ))
                .with_tooltip(strip.name.clone()),
        )
        .child(kit::text(Type::Strong, c.text, run.state_words(false)).flex_none());
    if strip.running {
        // The encounter and next name can shrink. Preserve the number that distinguishes
        // two copies of the same creature, even beside the latest roll.
        if let Some(turn) = &strip.current {
            let width = window.viewport_size().width - root.rail_width(window, cx);
            let room = if strip.not_saved || strip.conflict.is_some() || strip.sync_error.is_some()
            {
                width / 8.
            } else {
                // Keep the compact allowance for actions and roll history. Give
                // extra space to the turn first, up to half the strip.
                let extra = window.viewport_size().width - gpui::px(crate::gui::WINDOW_MIN_SIZE.0);
                ((width - extra) / 5. + extra).min(width / 2.)
            };
            let full = format!("{turn}’s turn");
            let shown = if super::measure::width(window, Type::Name, &full) <= room {
                full
            } else {
                super::measure::fit_name(window, Type::Name, turn, room)
            };
            line = line.child(kit::named_target(
                kit::text(Type::Name, c.turn.current, shown)
                    .id("run-strip-current")
                    .flex_none()
                    .whitespace_nowrap()
                    .with_tooltip(turn.clone()),
                gpui::Role::Label,
                format!("Current turn: {turn}"),
            ));
        } else if run.state().nobody_present() {
            line = line.child(
                div()
                    .id("run-strip-empty")
                    .min_w_0()
                    .child(kit::text::one_line(
                        Type::Strong,
                        c.result.warning,
                        "Nobody present",
                    ))
                    .with_tooltip(NOBODY_PRESENT.to_owned()),
            );
        }
        if reminders.is_none()
            && let Some(next) = &strip.next
        {
            line = line.child(
                div()
                    .id("run-strip-next")
                    .min_w_0()
                    .child(kit::text::one_line(
                        Type::Small,
                        c.turn.next,
                        format!("Next: {next}"),
                    ))
                    .with_tooltip(next.clone()),
            );
        }
    }
    // Give sync and save problems priority on a crowded strip. History stays on the rail.
    line = if strip.conflict.is_some()
        || strip.sync_error.is_some()
        || strip.not_saved
        || strip.sync_stopped
        || reminders.is_some()
        || run.undo_refused().is_some()
    {
        line.child(div().flex_1())
    } else {
        line.child(crate::gui::live_rolls::space(&root.app.party.reader, cx))
    };
    // The strip reads from its right edge: Next turn, Back to fight, Not saved, Sync stopped, a sync
    // error, a conflict. Left to right that is the reverse.
    if let Some(name) = &strip.conflict {
        let full = format!("Sync conflict: {name}");
        let room = (window.viewport_size().width - root.rail_width(window, cx)) / 4.;
        let shown = if super::measure::width(window, Type::Small, &full) > room {
            let left = room - super::measure::width(window, Type::Small, "Conflict: ");
            format!(
                "Conflict: {}",
                super::measure::fit_name(window, Type::Small, name, left)
            )
        } else {
            full.clone()
        };
        line = line.child(
            div().flex_none().whitespace_nowrap().child(
                kit::status_link(
                    "run-strip-conflict",
                    kit::Status::new(icons::WARN, shown, c.sync.conflict),
                )
                .hint(full)
                .on_click(cx.listener(
                    |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                        super::review_conflict(root, None);
                        root.show_page(Page::Run, cx);
                    },
                )),
            ),
        );
    }
    if let Some(name) = strip
        .sync_error
        .as_ref()
        .filter(|_| !strip.sync_stopped && strip.conflict.is_none())
    {
        let room = (window.viewport_size().width - root.rail_width(window, cx)) / 4.;
        let left = room - super::measure::width(window, Type::Small, "Sync error: ");
        let shown = super::measure::fit_name(window, Type::Small, name, left);
        let status = kit::Status::new(icons::ERROR, format!("Sync error: {shown}"), c.result.error);
        line = line.child(
            div().flex_none().whitespace_nowrap().child(
                kit::status_link("run-strip-sync-error", status)
                    .hint(format!("Open Correct to review the sync error for {name}."))
                    .on_click(cx.listener(|root, _, _, cx| {
                        super::review_error(root);
                        root.show_page(Page::Run, cx);
                    })),
            ),
        );
    }
    // The rail says `Sync stopped` on every page, as a link to Party; the strip does not say
    // it again.
    if strip.sync_stopped && !root.app.party.sync_stopped {
        line = line.child(kit::status(&super::status(&party::SyncStopped::rail())));
    }
    if strip.not_saved {
        let words = run.save_problem().expect("a failed save has a cause");
        let status = kit::status(&kit::Status::of(
            &crate::design::save_row::SaveWord::NotSaved.status(),
        ));
        line = line.child(kit::target(
            div()
                .id("run-strip-save")
                .child(status)
                .with_tooltip(words.clone()),
            words,
        ));
    }
    if strip.running {
        // The run's one Undo of its newest step (`Run::undo`), as on the Run page, offered
        // only while that step is a Next turn: the strip's Undo takes back only what the strip
        // does. Another step is undone on the Run page. A refusal stands before it in words,
        // until the next Undo or step.
        if let Some(refusal) = run.undo_refused() {
            let words = format!("Not undone: {}", refusal.words());
            line = line.child(kit::target(
                div()
                    .id("run-strip-not-undone")
                    .min_w_0()
                    .child(kit::text::one_line(
                        Type::Small,
                        c.result.error,
                        words.clone(),
                    ))
                    .with_tooltip(words.clone()),
                words,
            ));
        }
        if let Some((_, count, full)) = reminders {
            let words = if count == "1" {
                "1 reminder".into()
            } else {
                format!("{count} reminders")
            };
            line = line.child(div().flex_none().child(turn_reminder(
                "run-strip-reminders",
                words,
                full,
            )));
        }
        if run.newest_is_next_turn() {
            line = line.child(
                // No key letter: U is the Run page's own key. Ctrl+Z presses it with the
                // keyboard in the strip, its own scope.
                super::undo_button_keyed(
                    run,
                    &strip_scope(),
                    ("run-strip-undo", "Undo turn".to_owned()),
                    (Density::Read, false),
                    super::on_run_plain(cx, |run| {
                        if run.newest_is_next_turn() {
                            run.undo();
                        }
                    }),
                ),
            );
        }
    }
    line = line.child(
        kit::Button::secondary("run-strip-back", back)
            .density(Density::Read)
            .on_click(cx.listener(|root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                root.show_page(Page::Run, cx);
            })),
    );
    if strip.running {
        line = line.child(
            kit::Button::secondary("run-strip-next-turn", "Next turn")
                .icon(icons::NEXT)
                .density(Density::Read)
                .blocked(run.state().nobody_present().then_some(NOBODY_PRESENT))
                .on_click(kit::clicked(cx, |root| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.next_turn();
                    }
                    root.app
                        .sessions
                        .after_a_step_back_to_note(root.app.notes_gave_way);
                })),
        );
    }
    line.into_any_element()
}
