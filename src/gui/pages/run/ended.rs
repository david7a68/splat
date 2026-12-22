//! A fight that ended: its final state and the loot, with sync, Prep and the Log beside them.
use super::{header, on_run, panel, roster};
use crate::encounter_run::loot::{Holder, LootLine, found_values, plain_roll_words};
use crate::encounter_run::{Panel, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};
use theme::{Density, Type, colors};

pub(super) fn render(
    root: &mut SplatRoot,
    room: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let size = window.viewport_size();
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let sync = panel::sync_block(run, cx);
    let opened = matches!(run.page.panel, Panel::Log | Panel::Encounter);
    let show_panel = !run.page.hide_panel && (sync.is_some() || opened);
    let side = super::Side::Ended;
    let panel_width = side.width(room, size.width, cx);
    let width = if show_panel {
        room - panel_width - theme::M
    } else {
        room
    };
    let rewards = root.pages.run.copy_button(run, super::CopyOf::Rewards, cx);
    let add = reward_row(
        &mut root.app.sessions,
        &mut root.app.timeline,
        run.id(),
        Some(run),
        None,
        cx,
    );
    let rewards = kit::wrapping_row()
        .gap(theme::S)
        .child(rewards)
        .children(add);

    let line = f32::from(width - theme::S - theme::SCROLL_BAR_WIDTH);
    let line = line.min(theme::RUN_LARGE.max_width);
    let height = f32::from(size.height);
    let order = &run.state().order;
    let plan = roster::Plan::new(run, order, line, height - 160.0, window);
    let handle = root.pages.run.final_scroll.clone();
    let rows = plan.rows(root, run, order, &handle, height, false, window, cx);
    let state = kit::v_flex()
        .max_w(px(theme::RUN_LARGE.max_width))
        .child(kit::text::group_label("Final state", 0))
        .child(plan.labels(order.len()))
        .child(rows)
        .child(kit::gap(theme::L))
        .child(loot_section(&root.pages.run, run, rewards, cx));
    let state = kit::scroll::scroll_column_with("run-final-state", &handle, state);
    let left = kit::v_flex().w(width).flex_none().h_full().pr(theme::S);
    let mut body = kit::flex_row().flex_1().min_h_0().child(left.child(state));
    if show_panel {
        let id = format!("run-ended-{}-{:?}", run.id(), run.page.panel);
        let scroll = root.pages.run.panel_scroll(&id);
        // What sync still needs stays above the Log and Prep.
        let mut column = kit::v_flex().gap(theme::XS).children(sync);
        if opened {
            let title = panel::fight_title(run.page.panel).to_owned();
            column = column.child(panel::heading(run.page.panel, title, cx));
        }
        column = match run.page.panel {
            Panel::Log => column.child(panel::log(&root.pages.run, run, cx)),
            Panel::Encounter => column.child(panel::prep(run, &scroll, cx)),
            _ => column,
        };
        let column = kit::scroll::scroll_column_with("run-ended-panel", &scroll, column);
        let panel = panel::frame("run-panel-fight-tabs", panel_width).child(column);
        let panel = kit::target(panel, "run-ended-panel-body").into_any_element();
        body = body.child(div().w(theme::M).flex_none()).child(
            side.column(room, size.width)
                .render(room, panel, window, cx),
        );
    }
    let notes = super::footer::notes("run-messages", run.notes(), cx);
    kit::v_flex()
        .size_full()
        .child(header::path(run, None, cx))
        .child(top(run, room, cx))
        .child(kit::rule())
        .child(kit::gap(theme::S))
        .child(body)
        .children(kit::panes::message_footer("run-ended", notes))
        .into_any_element()
}

fn top(run: &Run, room: Pixels, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let title = kit::text::one_line(Type::Title, colors().text, run.state_words(false));
    let title = kit::v_flex()
        .flex_1()
        .min_w_0()
        .child(title)
        .child(kit::secondary_text(run.state().phase.outcome_words()))
        .child(kit::secondary_text(run.rewards().xp_words()));
    // Undo of the ending continues the fight too.
    let resume = (!run.undo_continues()).then(|| match run.continue_words() {
        Some(reason) => kit::secondary_text(reason)
            .max_w(theme::L * 15.0)
            .into_any_element(),
        None => kit::Button::secondary("run-continue-fight", "Continue fight")
            .icon(icons::RUN)
            .density(Density::Glance)
            .on_click(on_run(cx, |run| run.page.wants_unend = true))
            .into_any_element(),
    });
    let actions = kit::h_flex()
        .gap(theme::S)
        .justify_end()
        .child(header::history(run, Density::Glance, cx).max_w(theme::L * 24.0))
        .children(resume);
    let summary = kit::button::toolbar(super::footer::close_button(run, cx))
        .gap(theme::M)
        .min_h(theme::L * 4.0)
        .flex_1()
        .min_w_0()
        .child(title);
    let line = if room < px(theme::RUN_REGULAR.max_width) {
        kit::v_flex()
    } else {
        kit::h_flex().gap(theme::S)
    };
    kit::v_flex()
        .flex_none()
        .child(line.child(summary).child(actions))
        .children(run.close_reason().map(kit::secondary_text))
}

/// One loot line. A note's name in it is a link.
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

fn loot_list(run: &Run, holder: &Holder, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let c = colors();
    let mut column = kit::v_flex().gap(theme::XS);
    for (at, line) in run.loot_lines(holder).enumerate() {
        // A table can give the same words twice.
        let id = |n: usize| ElementId::Name(format!("run-loot-{}-{at}-{n}", holder.key).into());
        match line {
            LootLine::Text(words) => {
                column = column.child(loot_line(id(0), "•", words, None, cx));
            }
            LootLine::Found { key, times, found } => {
                if !holder.open {
                    column = column.child(kit::secondary_text("Included in rewards"));
                }
                let dice = found.first().map_or("", |one| one.dice.as_str());
                let mut source = Some(format!(
                    "{} · {} on {dice}",
                    plain_roll_words(times, &key),
                    found_values(found)
                ));
                if found.len() != 1 {
                    column = column.children(source.take().map(kit::secondary_text));
                }
                for (n, one) in found.iter().enumerate() {
                    let line = loot_line(id(n), icons::DICE, &one.text, source.take(), cx);
                    column = column.child(line);
                }
            }
            LootLine::Waiting(pick) => {
                let problem = pick.problem();
                let plain = pick.words();
                let table = pick.dice().filter(|_| problem.is_none()).map(str::to_owned);
                let cannot = kit::Status::new(icons::WARN, "Cannot roll", c.result.warning);
                let id = ElementId::Name(format!("run-loot-roll-{}-{at}", holder.key).into());
                let roll = kit::Button::secondary(id, "Roll")
                    .icon(icons::DICE)
                    .name(format!("Roll {plain} for {}", holder.name))
                    .density(Density::Read)
                    .blocked(problem.clone())
                    .on_click(on_run(cx, move |run| {
                        run.roll_loot(std::slice::from_ref(&pick));
                    }));
                let line = kit::h_flex()
                    .gap(theme::S)
                    .child(kit::icon(icons::DICE, Type::Body, c.muted))
                    .child(kit::body_text(plain))
                    .children(table.map(|dice| kit::secondary_text(format!("· {dice}"))))
                    .when(problem.is_some(), |line| line.child(kit::status(&cannot)))
                    .child(roll);
                column = column
                    .child(line)
                    .children(problem.map(kit::secondary_text));
            }
        }
    }
    column
}

/// The loot on a creature's card: a summary while it stands, the list with its rolls once it is
/// down.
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

/// Each fallen creature's loot and the encounter's, then what the standing creatures keep.
fn loot_section(
    page: &super::State,
    run: &Run,
    rewards: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let holders = run.holders();
    let column = kit::v_flex().gap(theme::XS);
    if holders.is_empty() {
        return column.child(rewards);
    }
    let (open, standing): (Vec<Holder>, Vec<Holder>) =
        holders.into_iter().partition(|holder| holder.open);
    let pending = run.unrolled(&open);
    let ready = pending.ready.len();
    let mut counts = Vec::new();
    if ready > 0 {
        let lines = crate::design::count(ready, "line ready", "lines ready");
        let rolls = crate::design::count(pending.rolls, "roll", "rolls");
        counts.push(format!("{lines}, {rolls}"));
    }
    if pending.blocked > 0 {
        let (one, many) = ("line needs a table", "lines need a table");
        counts.push(crate::design::count(pending.blocked, one, many));
    }
    let nothing = run.loot_markdown(&run.reward_holders()).is_empty();
    let copy = page
        .copy_button(run, super::CopyOf::Loot, cx)
        .blocked(nothing.then_some("Creatures still standing keep their unrolled loot."));
    let heading = kit::h_flex()
        .flex_wrap()
        .gap(theme::S)
        .child(kit::text::group_label("Loot", 0))
        .child(kit::secondary_text(counts.join(" · ")).flex_1())
        .when(ready > 1, |heading| {
            let roll = kit::Button::secondary("run-loot-roll-all", "Roll all")
                .icon(icons::DICE)
                .density(Density::Read)
                .on_click(on_run(cx, move |run| run.roll_loot(&pending.ready)));
            heading.child(roll)
        })
        .child(copy);
    let mut lists = |mut column: gpui::Div, holders: &[Holder]| {
        for holder in holders {
            column = column
                .child(kit::text(Type::Strong, colors().text, holder.name.clone()))
                .child(loot_list(run, holder, cx))
                .child(kit::gap(theme::S));
        }
        column
    };
    let column = lists(column.child(heading).child(rewards), &open);
    let standing = (!standing.is_empty()).then(|| {
        let (one, many) = ("creature still carries loot", "creatures still carry loot");
        let title = crate::design::count(standing.len(), one, many);
        let words = "Only rolled items go into Copy loot and Add rewards. Standing creatures keep the rest.";
        let inner = kit::v_flex().gap(theme::XS).child(kit::secondary_text(words));
        kit::Section::new("run-loot-standing", title, false).child(lists(inner, &standing))
    });
    column.children(standing).child(kit::gap(theme::M))
}
