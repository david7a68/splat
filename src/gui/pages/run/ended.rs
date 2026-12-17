//! The Ended phase: the title
//! with the outcome, the save state, Undo of the ending or Continue fight (or why not), Close
//! run; the final state's rows and the loot; beside them sync, Prep and the combat log.
use super::{on_run, panel, roster};
use crate::encounter_run::loot::{Holder, LootLine};
use crate::encounter_run::{Panel, Run, Unend};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px,
};
use theme::{Density, Type, colors};

#[cfg(test)]
thread_local! {
    /// How many final-state rows the last frame built (a test of the virtual list).
    pub(super) static ROWS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Ended phase.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let room = super::page_width(root, window, cx);
    let window_width = window.viewport_size().width;
    let height = window.viewport_size().height;
    let side = super::side_width(super::Side::Ended, room, window_width, cx);
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let outcome = run.state().phase.outcome_words();
    let sync = panel::sync_block(run, cx);
    let show_panel = !run.page.hide_panel()
        && (sync.is_some() || matches!(run.page.panel(), Panel::Log | Panel::Encounter));
    let rows_width = if !show_panel {
        room
    } else {
        room - side - theme::M
    };
    let order = run.state().order.clone();
    let plan = roster::plan_cached(
        &mut root.pages.run.final_plan_cache,
        run,
        &order,
        f32::from(rows_width - theme::S - theme::SCROLL_BAR_WIDTH).min(theme::RUN_LARGE.max_width),
        f32::from(height) - 160.0,
        roster::Spare::Keep,
        window,
    );
    let title = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(kit::text::one_line(
            Type::Title,
            colors().text,
            run.state_words(false),
        ))
        .child(kit::secondary_text(outcome))
        // The XP line `Add rewards` writes in the session note, from the same rewards.
        .child(kit::secondary_text(run.rewards().xp_words()));
    // Reserve the same space before and after a loot roll. Undo can change its words
    // and Continue fight can appear without moving the loot under the pointer.
    let edge = room;
    let undo_room = (theme::L * 14.0).min(edge - theme::L * 11.0);
    let continue_room = (theme::L * 15.0).min(edge - undo_room - theme::S);
    let close_room = theme::L * 11.0;
    let stacked = edge < undo_room + continue_room + close_room + theme::L * 20.0;
    let redo = run.redo_label().is_some();
    let available = if redo {
        undo_room - super::header::redo_width(window)
    } else {
        undo_room
    };
    let undo = kit::h_flex()
        .w(undo_room)
        .flex_none()
        .gap(theme::S)
        .justify_end()
        .children(ended_undo(run, available, window, cx))
        .when(redo, |line| {
            line.child(super::header::redo(run, window, cx))
        });
    let resume = continue_fight(run, continue_room, cx);
    let reason = run.close_reason().map(kit::secondary_text);
    let summary = kit::button::toolbar(super::footer::close_button(run, cx))
        .gap(theme::M)
        .min_h(theme::L * 4.0)
        .flex_1()
        .min_w_0()
        .child(title);
    let actions = kit::h_flex().gap(theme::S).justify_end();
    let header = if stacked {
        kit::v_flex().w(edge).child(summary).children(reason).child(
            actions
                .w(edge)
                .min_h(theme::L * 3.0)
                .child(undo)
                .children(resume),
        )
    } else {
        kit::v_flex()
            .w(edge)
            .child(
                kit::h_flex()
                    .gap(theme::S)
                    .child(summary)
                    .child(actions.child(undo).children(resume)),
            )
            .children(reason)
    };
    // Only the rows in view (and a view's height each side) are built, as in the live roster:
    // a long roster's end costs a frame what a short one does (`kit::placed_rows`). The rows
    // start under the heading, well inside that margin.
    let handle = root.pages.run.final_scroll.clone();
    let places: Vec<(f32, f32)> = plan
        .spans(&order)
        .iter()
        .map(|&(top, bottom, _)| (top, bottom))
        .collect();
    #[cfg(test)]
    ROWS_BUILT.set(0);
    let rows = kit::placed_rows(&places, &handle, f32::from(height), |at| {
        #[cfg(test)]
        ROWS_BUILT.with(|built| built.set(built.get() + 1));
        roster::row(
            root,
            run,
            order[at],
            roster::TurnMark::None,
            &plan,
            (at, roster::Use::Final),
            window,
            cx,
        )
    });
    let rewards = reward_row(
        &mut root.app.sessions,
        &mut root.app.timeline,
        run.id(),
        Some(run),
        None,
        cx,
    );
    let rewards = Some(
        kit::wrapping_row()
            .gap(theme::S)
            .child(root.pages.run.copy_button(run, super::CopyOf::Rewards, cx))
            .children(rewards)
            .into_any_element(),
    );
    let left = kit::v_flex()
        .w(rows_width)
        .flex_none()
        .h_full()
        .pr(theme::S)
        .child(kit::scroll::scroll_column_with(
            "run-final-state",
            &handle,
            kit::v_flex()
                .max_w(px(theme::RUN_LARGE.max_width))
                .child(kit::text::group_label("Final state", 0))
                .child(roster::labels(&plan, order.len()))
                .child(rows)
                .child(kit::gap(theme::L))
                .children(loot_section(&root.pages.run, run, rewards, cx)),
        ));
    let mut body = kit::flex_row().flex_1().min_h_0().child(left);
    if show_panel {
        let id = format!("run-ended-{}-{:?}", run.id(), run.page.panel());
        let scroll = root.pages.run.panel_scroll(&id);
        let panel = ended_panel(&root.pages.run, run, side, sync, &scroll, cx).into_any_element();
        body = body.child(div().w(theme::M).flex_none()).child(
            super::side_column(super::Side::Ended, room, window_width)
                .render(room, panel, window, cx),
        );
    }
    let messages = super::footer::messages(run, false, cx);
    kit::v_flex()
        .size_full()
        .child(super::header::path(run, None, cx))
        .child(header.flex_none())
        .child(kit::rule())
        .child(kit::gap(theme::S))
        .child(body)
        .children(kit::panes::message_footer("run-ended", messages))
        .into_any_element()
}

/// Undo of the ending already continues the fight.
fn continue_fight(
    run: &Run,
    room: gpui::Pixels,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if run.undo_continues() && run.undo_blocked().is_none() {
        return None;
    }
    Some(if let Some(reason) = run.continue_words() {
        kit::secondary_text(reason).max_w(room).into_any_element()
    } else {
        kit::Button::secondary("run-continue-fight", "Continue fight")
            .icon(icons::RUN)
            .density(Density::Glance)
            .on_click(on_run(cx, |run| run.page.request_unend(Unend::Continue)))
            .into_any_element()
    })
}

fn ended_undo(
    run: &Run,
    room: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<kit::Undo> {
    if run.step_count() == 0 || run.undo_blocked().is_some() {
        return None;
    }
    let (words, key) = super::header::undo_words(run, room, window, cx);
    let undo = super::undo_button(
        run,
        &super::page_scope(),
        ("run-undo", words),
        Density::Glance,
        super::on_run_plain(cx, |run| {
            run.undo();
            run.page.return_to_side();
        }),
    );
    Some(if key.is_some() {
        undo
    } else {
        undo.fixed_width()
    })
}

/// Keep unfinished sync decisions above the selected view. Log opens on ending
/// a fight. A deliberate close leaves more room for the final state.
fn ended_panel(
    page: &super::State,
    run: &Run,
    width: gpui::Pixels,
    sync: Option<AnyElement>,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let mut column = kit::v_flex().gap(theme::XS).children(sync);
    if matches!(run.page.panel(), Panel::Encounter | Panel::Log) {
        column = column.child(panel::heading(run.page.panel(), cx)).child(
            if run.page.panel() == Panel::Log {
                panel::log(page, run, cx)
            } else {
                panel::prep(run, scroll, cx)
            },
        );
    }
    kit::target(
        kit::tabs::scope(kit::v_flex(), "run-panel-fight-tabs")
            .w(width)
            .flex_none()
            .h_full()
            .pl(theme::L)
            .border_l(theme::HAIRLINE_WIDTH)
            .border_color(c.hairline)
            .child(kit::scroll::scroll_column_with(
                "run-ended-panel",
                scroll,
                column,
            )),
        "run-ended-panel-body",
    )
}

/// One loot line: its mark, the words (a note's name as a link), and where a roll came from.
pub(crate) fn loot_line(
    id: ElementId,
    mark: &'static str,
    line: &str,
    source: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let item = crate::gui::pages::encounters::reward(id, line, cx);
    kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .gap(theme::XS)
        .child(if mark == "•" {
            kit::text(Type::Body, c.muted, "•")
        } else {
            kit::icon(mark, Type::Body, c.muted)
        })
        .child(item)
        .children(source.map(kit::secondary_text))
}

/// A holder's loot lines: plain lines, rolled lines with their roll, and a Roll for each line
/// still to roll (`loot_list`).
fn loot_list(run: &Run, holder: &Holder, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let mut column = kit::v_flex().gap(theme::XS);
    for (at, line) in run.loot_lines(holder).enumerate() {
        // Repeated results from a table each have a distinct keyboard target.
        let id = |n: usize| ElementId::Name(format!("run-loot-{}-{at}-{n}", holder.key).into());
        if !holder.open && matches!(line, LootLine::Found { .. }) {
            column = column.child(kit::secondary_text("Included in rewards"));
        }
        match line {
            LootLine::Text(words) => {
                column = column.child(loot_line(id(0), "•", words, None, cx));
            }
            LootLine::Found { key, found, .. } if found.len() == 1 => {
                let source = format!(
                    "{key} · {} on {}",
                    crate::encounter_run::loot::found_values(found),
                    found[0].dice
                );
                column = column.child(loot_line(
                    id(0),
                    icons::DICE,
                    &found[0].text,
                    Some(source),
                    cx,
                ));
            }
            LootLine::Found { key, times, found } => {
                let plain = crate::encounter_run::loot::plain_roll_words(times, &key);
                let dice = found.first().map_or("", |one| one.dice.as_str());
                column = column.child(kit::secondary_text(format!(
                    "{plain} · {} on {dice}",
                    crate::encounter_run::loot::found_values(found)
                )));
                for (n, one) in found.iter().enumerate() {
                    column = column.child(loot_line(id(n), icons::DICE, &one.text, None, cx));
                }
            }
            LootLine::Waiting(pick) => {
                let problem = pick.problem();
                let plain = pick.words();
                let table = pick.dice().filter(|_| problem.is_none());
                column = column.child(
                    kit::h_flex()
                        .gap(theme::XS)
                        .child(kit::icon(icons::DICE, Type::Body, c.muted))
                        .child(kit::body_text(plain.clone()))
                        .children(table.map(|dice| kit::secondary_text(format!("· {dice}"))))
                        .when(problem.is_some(), |line| {
                            line.child(kit::status(&kit::Status::new(
                                icons::WARN,
                                "Cannot roll",
                                c.result.warning,
                            )))
                        })
                        .child(div().w(theme::S).flex_none())
                        .child(
                            kit::Button::secondary(
                                ElementId::Name(
                                    format!("run-loot-roll-{}-{at}", holder.key).into(),
                                ),
                                "Roll",
                            )
                            .icon(icons::DICE)
                            .name(format!("Roll {plain} for {}", holder.name))
                            .density(Density::Read)
                            .blocked(problem.clone())
                            .on_click(on_run(cx, move |run| {
                                run.roll_loot(std::slice::from_ref(&pick))
                            })),
                        ),
                );
                if let Some(problem) = problem {
                    column = column.child(kit::secondary_text(problem));
                }
            }
        }
    }
    column
}

/// The loot on a creature's card in the stat block tab (`card_loot`): a summary while it
/// stands, the list with its rolls once it is down.
pub(super) fn card_loot(
    run: &Run,
    index: usize,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let p = &run.state().participants[index];
    let lines = p.loot_lines();
    if lines.is_empty() {
        return None;
    }
    let holder = Holder {
        key: p.key.clone(),
        name: p.shown_name(),
        lines,
        open: p.hp() == Some(0),
    };
    if !holder.open {
        let summary: Vec<String> = holder
            .lines
            .iter()
            .map(|line| splat_encounters_ui::loot_editor::plain(line))
            .collect();
        return Some(
            kit::flex_row()
                .gap(theme::XS)
                .pb(theme::S)
                .child(kit::icon(icons::LOOT, Type::Small, c.muted))
                .child(kit::secondary_text(format!(
                    "Loot · {}",
                    summary.join(", ")
                )))
                .into_any_element(),
        );
    }
    Some(
        kit::v_flex()
            .gap(theme::XS)
            .pb(theme::S)
            .child(kit::text::group_label("Loot", 0))
            .child(loot_list(run, &holder, cx))
            .into_any_element(),
    )
}

pub(crate) fn xp_choice(
    key: ElementId,
    offer: &crate::sessions::page::RewardOffer,
    cx: &mut Context<SplatRoot>,
) -> kit::Checkbox {
    let (id, note, include) = (offer.run, offer.note(), offer.include_xp);
    kit::Checkbox::new(key, "Include XP", include).on_click(kit::clicked(cx, move |root| {
        root.app
            .sessions
            .gv_set_reward_xp(id, note, !include, &mut root.app.timeline);
    }))
}

/// The destination belongs to the fight, even if a different session is open.
pub(crate) fn reward_row(
    sessions: &mut crate::sessions::page::Sessions,
    book: &mut crate::timeline::Book,
    id: uuid::Uuid,
    run: Option<&Run>,
    history: Option<(
        &str,
        &crate::encounter_run::loot::Rewards,
        &crate::encounter_run::RunTarget,
    )>,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    use crate::sessions::page::{RewardRow, RewardStatus};
    if run.is_some_and(|run| !run.ended()) {
        return None;
    }
    let (shown, choices) = match sessions.gv_run_rewards(book, id) {
        Ok(Some(RewardRow::Ready(shown, choices))) => (Some(shown), choices),
        Ok(Some(RewardRow::Choose(choices))) => (None, Some(choices)),
        Ok(None) => {
            let event = book.run_events().of_run(id).next()?.1.id.clone();
            return Some(
                kit::wrapping_row()
                    .gap(theme::S)
                    .child(kit::secondary_text(
                        "To add rewards, assign this fight to a session.",
                    ))
                    .child(
                        kit::Button::quiet("rewards-timeline", "Open in Timeline")
                            .density(Density::Read)
                            .on_click(kit::clicked(cx, move |root| {
                                root.app.sessions.wants_event = Some(event.clone())
                            })),
                    )
                    .into_any_element(),
            );
        }
        Err(why) => return Some(kit::secondary_text(why).into_any_element()),
    };
    let mut row = kit::h_flex().flex_wrap().gap(theme::S);
    if let Some(choices) = choices {
        let root = cx.entity();
        let trigger = kit::Button::secondary("rewards-session-choice", "Choose session")
            .icon_after(icons::DOWN)
            .density(Density::Read);
        row = row.child(
            kit::MenuButton::new("rewards-sessions", trigger)
                .heading("Session for rewards")
                .items_when_open(move || {
                    choices
                        .iter()
                        .map(|(note, label)| {
                            let note = *note;
                            let root = root.clone();
                            kit::MenuItem::keyed(note.to_string(), label.clone()).on_click(
                                move |_, _, cx| {
                                    root.update(cx, |root, cx| {
                                        root.app.sessions.gv_choose_reward_session(id, note);
                                        cx.notify();
                                    });
                                },
                            )
                        })
                        .collect()
                }),
        );
    }
    let Some(mut shown) = shown else {
        return Some(
            row.child(kit::secondary_text("This fight spans several sessions."))
                .into_any_element(),
        );
    };
    shown.offer.file = history
        .map(|(_, _, file)| file.clone())
        .or_else(|| run?.live_info().map(|row| row.target()));
    let label = if history.map(|(label, _, _)| label) == Some(shown.session.as_str()) {
        "Rewards".into()
    } else {
        shown.session.clone()
    };
    row = row.child(kit::secondary_text(label).min_w_0());
    let add = shown.status == RewardStatus::Available;
    let ready = |run: &Run| !run.needs_save() && run.ended();
    let expected = history
        .map(|(_, rewards, _)| rewards.clone())
        .or_else(|| run.map(Run::rewards));
    let recorded = shown.recorded.as_deref();
    let (loot_differs, xp_differs) = recorded
        .zip(expected.as_ref())
        .map(|(record, rewards)| {
            (
                record.loot != rewards.loot,
                record
                    .xp
                    .as_ref()
                    .is_some_and(|xp| *xp != rewards.xp_line().0),
            )
        })
        .unwrap_or_default();
    let pending = expected.as_ref().map_or(0, |rewards| rewards.not_rolled);
    let note = shown.note();
    let notice = shown.notice.clone();
    let scope = kit::UndoScope::new("run-rewards");
    let mut details = scope.column().gap(theme::XS);
    match shown.status {
        RewardStatus::InNotes => row = row.child(crate::gui::pages::sessions::in_notes()),
        RewardStatus::InDraft => row = row.child(kit::secondary_text("In draft")),
        RewardStatus::Available => {
            row = row.child(xp_choice("run-reward-xp".into(), &shown.offer, cx));
            if let Some(review) = shown.offer.review() {
                details = details.child(kit::secondary_text(review));
            }
        }
    }
    if let Some(recorded) = recorded {
        let xp = recorded.xp.as_deref().unwrap_or("No XP");
        let words = if xp_differs {
            format!("Recorded · {xp}. XP differs from the fight.")
        } else {
            format!("Recorded · {xp}")
        };
        details = details.child(kit::secondary_text(words));
    }
    let review = shown.offer.review().is_some();
    if add || shown.can_undo() {
        let order = shown.undo_order();
        let press = kit::on_window_act(cx, move |root, _, cx| {
            let app = &mut root.app;
            let run = app.encounters.run().filter(|run| run.id() == id);
            if add && !run.is_none_or(ready) {
                return;
            }
            let directory = app
                .campaigns
                .active_campaign()
                .and_then(|campaign| app.encounters.run_directory(&campaign));
            app.sessions.gv_press_run_rewards(
                &shown,
                &mut app.timeline,
                directory.as_deref(),
                expected.as_ref(),
                app.encounters.saved_files(),
            );
            cx.notify();
        });
        row = if add {
            row.child(
                kit::Button::secondary("run-reward-add", "Add rewards")
                    .density(Density::Read)
                    .blocked(
                        (!run.is_none_or(ready)).then_some("Save the fight before adding rewards."),
                    )
                    .on_click(move |_, window, cx| press(window, cx)),
            )
        } else {
            row.child(kit::Undo::new(
                &scope,
                order,
                kit::Button::quiet("run-reward-undo", "Undo add rewards").density(Density::Read),
                press,
            ))
        };
    }
    if history.is_some() || loot_differs || xp_differs || review {
        row = row.child(
            kit::Button::quiet("run-reward-note", "Open session note")
                .density(Density::Read)
                .on_click(
                    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                        root.app.sessions.gv_open_session(note);
                        root.show_page(crate::Page::Sessions, cx);
                    }),
                ),
        );
    }
    Some(
        details
            .child(row)
            .when(add && pending > 0, |column| {
                let lines = crate::design::count(pending, "loot line", "loot lines");
                column.child(kit::secondary_text(format!(
                    "Add rewards will mark {lines} as not rolled."
                )))
            })
            .when(loot_differs, |column| {
                column.child(kit::secondary_text(
                    "The loot differs from the session note.",
                ))
            })
            .children(notice.map(kit::secondary_text))
            .into_any_element(),
    )
}

/// The ended view's loot (`loot_section`): each fallen creature's and the encounter's, `Roll
/// all`, `Copy loot`, and the creatures still standing in a section.
fn loot_section(
    page: &super::State,
    run: &Run,
    rewards: Option<AnyElement>,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let holders = run.holders();
    if holders.is_empty() {
        return rewards;
    }
    let (open, standing): (Vec<Holder>, Vec<Holder>) =
        holders.into_iter().partition(|holder| holder.open);
    let pending = run.unrolled(&open);
    let left = pending.ready.len();
    // The fight's rewards, as `Add rewards` writes them: one list for both.
    let markdown = run.loot_markdown(&run.reward_holders());
    let mut heading = kit::h_flex()
        .flex_wrap()
        .gap(theme::S)
        .child(kit::text::group_label("Loot", 0));
    // A line can give several rolls. Count lines like Add rewards, including
    // blocked ones, even when all the other lines have already been rolled.
    let blocked = pending.blocked;
    let mut counts = Vec::new();
    if left > 0 {
        let lines = crate::design::count(left, "line ready", "lines ready");
        let rolls = crate::design::count(pending.rolls, "roll", "rolls");
        counts.push(format!("{lines}, {rolls}"));
    }
    if blocked > 0 {
        counts.push(crate::design::count(
            blocked,
            "line needs a table",
            "lines need a table",
        ));
    }
    if !counts.is_empty() {
        heading = heading.child(kit::secondary_text(counts.join(" · ")));
    }
    heading = heading.child(div().flex_1());
    if left > 1 {
        heading = heading.child(
            kit::Button::secondary("run-loot-roll-all", "Roll all")
                .icon(icons::DICE)
                .density(Density::Read)
                .on_click(on_run(cx, move |run| run.roll_loot(&pending.ready))),
        );
    }
    heading = heading.child(
        page.copy_button(run, super::CopyOf::Loot, cx).blocked(
            markdown
                .is_empty()
                .then_some("Creatures still standing keep their unrolled loot."),
        ),
    );
    let mut column = kit::v_flex()
        .gap(theme::XS)
        .child(heading)
        .children(rewards);
    for holder in &open {
        column = column
            .child(kit::text(Type::Strong, c.text, holder.name.clone()))
            .child(loot_list(run, holder, cx))
            .child(kit::gap(theme::S));
    }
    if !standing.is_empty() {
        let title = crate::design::count(
            standing.len(),
            "creature still carries loot",
            "creatures still carry loot",
        );
        let mut inner = kit::v_flex().gap(theme::XS)
            .child(kit::secondary_text("Only rolled items go into Copy loot and Add rewards. Standing creatures keep the rest."));
        for holder in &standing {
            inner = inner
                .child(kit::text(Type::Strong, c.text, holder.name.clone()))
                .child(loot_list(run, holder, cx))
                .child(kit::gap(theme::S));
        }
        column = column.child(kit::Section::new("run-loot-standing", title, false).child(inner));
    }
    Some(column.child(kit::gap(theme::M)).into_any_element())
}
