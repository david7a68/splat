//! A fight that ended: its final state and the loot, with sync, Prep and the Log beside them.
use super::{header, named, on_run, panel, roster};
use crate::encounter_run::loot::{Holder, LootLine, PendingLoot, found_values, plain_roll};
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
    let rewards = root
        .pages
        .run
        .copy_button(run, super::CopyOf::Rewards, cx)
        .flush();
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
    let order = run.state().listed();
    let plan = roster::Plan::new(run, &order, line, height - 160.0, window);
    let handle = root.pages.run.final_scroll.clone();
    let rows = plan.rows(root, run, &order, &handle, height, false, window, cx);
    let holders = run.holders();
    let pending = run.unrolled(&holders);
    let ready = pending.ready.len();
    let id = run.id();
    let words = if holders.is_empty() {
        "Show rewards"
    } else {
        "Show loot and rewards"
    };
    let jump = kit::Button::quiet("run-show-rewards", words)
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            root.pages.run.show_rewards = Some(id);
        }));
    let heading = kit::wrapping_row()
        .gap_x(theme::S)
        .child(kit::text::group_label("Final state", 0))
        .child(jump)
        .children((ready > 0).then(|| {
            kit::secondary_text(crate::design::count(
                ready,
                "loot line ready",
                "loot lines ready",
            ))
        }));
    let jump = root.pages.run.show_rewards.take() == Some(id);
    if jump {
        kit::pane_step::request("run-rewards-copy".into(), window, cx);
    }
    let loot = loot_section(&root.pages.run, run, holders, pending, rewards, cx);
    let state = kit::v_flex()
        .max_w(px(theme::RUN_LARGE.max_width))
        .child(heading)
        .child(plan.labels(order.len()))
        .child(rows)
        .child(kit::gap(theme::L))
        .child(kit::reveal::revealed(
            loot,
            jump.then_some(kit::reveal::Align::Top),
        ));
    let state = kit::scroll_column("run-final-state", state).tracked(&handle);
    // The head has the width that it had in Setup and in the fight, beside the place of the panel.
    let head = super::list_width(run, side, room, window, cx);
    let left = kit::v_flex()
        .w(width)
        .flex_none()
        .h_full()
        .child(top(root, run, head, window, cx).w(head))
        .child(kit::gap(theme::S))
        .child(div().flex_1().min_h_0().pr(theme::S).child(state));
    let mut body = kit::flex_row().flex_1().min_h_0().child(left);
    if show_panel {
        let id = format!("run-ended-{}-{:?}", run.id(), run.page.panel);
        let scroll = root.pages.run.panel_scroll(&id);
        let heading = opened.then(|| {
            let title = panel::fight_title(run.page.panel).to_owned();
            panel::heading(run.page.panel, title, cx)
        });
        let column = if run.page.panel == Panel::Log {
            super::log::render(&root.pages.run, run, Type::Small, cx)
        } else {
            let prep = opened.then(|| panel::prep(run, &scroll, cx));
            let column = kit::v_flex().gap(theme::XS).children(sync).children(prep);
            kit::scroll_column("run-ended-panel", column)
                .tracked(&scroll)
                .into_any_element()
        };
        let panel = panel::frame("run-panel-fight-tabs", panel_width)
            .children(heading)
            .child(div().flex_1().min_h_0().child(column));
        let panel = kit::target(panel, "run-ended-panel-body").into_any_element();
        body = body.child(div().w(theme::M).flex_none()).child(
            side.column(room, size.width)
                .render(room, panel, window, cx),
        );
    }
    let notes = super::footer::roster_notes(run, room, cx);
    kit::v_flex()
        .size_full()
        .child(body)
        .children(kit::panes::message_footer("run-ended", notes))
        .into_any_element()
}

fn top(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let title = run.state_words(false);
    let about = [run.state().phase.outcome_words(), run.rewards().xp_words()].join(" · ");
    let line = kit::text::one_line(Type::Small, colors().muted, about);
    let duplicate = root.app.encounters.open_duplicate_reason();
    let blocked = duplicate.or(run.continue_blocked);
    let undo_end = run.undo_continues();
    let go_on = !undo_end && blocked.is_none();
    let go_on = go_on.then(|| {
        kit::Button::secondary("run-continue-fight", "Continue fight")
            .icon(icons::RUN)
            .density(Density::Glance)
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                crate::gui::pages::sessions::fight::launch(root, None, |root, _| {
                    root.app.continue_open_run()
                })
            }))
    });
    let close = super::footer::close_button(run, cx).density(Density::Glance);
    let acts = kit::h_flex().gap(theme::S).children(go_on).child(close);
    let blocked = blocked.filter(|_| run.show_continue_reason());
    let why = [blocked, run.close_block()].into_iter().flatten();
    header::at_rest(root, run, (title, line, acts), None, width, window, cx)
        .children(why.map(kit::secondary_text))
}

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

fn loot_list<'a>(
    holder: &Holder,
    lines: impl IntoIterator<Item = (usize, LootLine<'a>)>,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let mut column = kit::v_flex().gap(theme::XS);
    for (at, line) in lines {
        let id = |n: usize| named(format!("run-loot-{}-{at}-{n}", holder.key));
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
                    plain_roll(times, &key),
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
                let id = named(format!("run-loot-roll-{}-{at}", holder.key));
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

pub(super) fn card_loot(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let p = &run.rows()[index];
    let holder = Holder {
        key: p.key.clone(),
        name: p.shown_name(),
        lines: p.loot_lines(),
        open: p.hp() == Some(0),
    };
    let heading = kit::text::group_label("Loot", 0);
    let column = kit::v_flex().gap(theme::XS).pb(theme::S).child(heading);
    (!holder.lines.is_empty())
        .then(|| column.child(loot_list(&holder, run.loot_lines(&holder).enumerate(), cx)))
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
            let event = book.of_run(id).next()?.1.id.clone();
            return Some(
                kit::wrapping_row()
                    .gap(theme::S)
                    .child(kit::secondary_text(
                        "To add rewards, assign this fight to a session.",
                    ))
                    .child(
                        kit::Button::quiet("rewards-timeline", "Open in Timeline")
                            .density(Density::Read)
                            .on_click(kit::clicked(cx, move |root| root.app.show_event(&event))),
                    )
                    .into_any_element(),
            );
        }
        Err(why) => return Some(kit::secondary_text(why).into_any_element()),
    };
    let mut row = kit::h_flex().flex_wrap().gap(theme::S);
    let several = choices.is_some();
    if let Some(choices) = choices {
        let choose = kit::on_edit(cx, move |root: &mut SplatRoot, note: &uuid::Uuid| {
            root.app.sessions.gv_choose_reward_session(id, *note);
        });
        row = row.child(
            kit::Dropdown::keyed(
                "rewards-sessions",
                "Session for rewards",
                choices.iter().cloned(),
                shown.as_ref().map(|row| row.offer.note()),
            )
            .placeholder("Choose session")
            .on_select(choose),
        );
    } else if let Some(shown) = &shown {
        let label = if history.map(|(label, _, _)| label) == Some(shown.session.as_str()) {
            "Rewards".into()
        } else {
            shown.session.clone()
        };
        row = row.child(kit::secondary_text(label).min_w_0());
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
    let add = shown.status == RewardStatus::Available;
    let ready = |run: &Run| !run.needs_save() && run.ended();
    let expected = history
        .map(|(_, rewards, _)| rewards.clone())
        .or_else(|| run.map(Run::rewards));
    let differs = |rewards: &crate::encounter_run::loot::Rewards| {
        shown.recorded.as_deref().is_some_and(|record| {
            let xp = record.xp.as_ref();
            record.loot != rewards.loot || xp.is_some_and(|xp| *xp != rewards.xp_line().0)
        })
    };
    let differs = expected.as_ref().is_some_and(differs);
    let pending = expected.as_ref().map_or(0, |rewards| rewards.not_rolled);
    let note = shown.offer.note();
    let scope = kit::PaneStop::new("run-rewards");
    let action = shown.offer.action();
    let review = shown.offer.review();
    let recorded = shown.recorded.as_deref().map(|record| {
        let xp = record.xp.as_deref().unwrap_or("No XP");
        format!("Recorded · {xp}")
    });
    let facts = [
        review
            .clone()
            .filter(|_| add)
            .map(|words| words.to_string()),
        recorded,
        shown.offer.xp_warning().filter(|_| add).map(str::to_owned),
        differs.then(|| "The session note differs from the fight.".to_owned()),
        (add && pending > 0).then(|| {
            let lines = crate::design::count(pending, "loot line", "loot lines");
            format!("{action} will mark {lines} as not rolled.")
        }),
        shown.notice.clone(),
    ];
    let opens_note = history.is_some() || differs || review.is_some() || (several && !add);
    let other_notes = crate::gui::pages::sessions::other_reward_notes(&shown.offer, cx);
    row = match shown.status {
        RewardStatus::InNotes => row.child(crate::gui::pages::sessions::in_notes()),
        RewardStatus::InDraft => row.child(kit::secondary_text("In draft")),
        RewardStatus::Available => row.child(xp_choice("run-reward-xp".into(), &shown.offer, cx)),
    };
    if add || shown.undo.is_some() {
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
                kit::Button::secondary("run-reward-add", action)
                    .density(Density::Read)
                    .blocked(
                        (!run.is_none_or(ready)).then_some("Save the fight before adding rewards."),
                    )
                    .on_click(move |_, window, cx| press(window, cx)),
            )
        } else {
            row.child(kit::undo_button(
                kit::Button::quiet("run-reward-undo", "Undo add rewards").density(Density::Read),
                press,
            ))
        };
    }
    if opens_note {
        row = row.child(
            kit::Button::quiet("run-reward-note", "Open session note")
                .density(Density::Read)
                .on_click(
                    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                        root.app.sessions.open(note);
                        root.show_page(crate::Page::Sessions, cx);
                    }),
                ),
        );
    }
    let facts = facts.into_iter().flatten().map(kit::secondary_text);
    let column = scope
        .column()
        .gap(theme::XS)
        .child(row)
        .children(other_notes)
        .children(facts);
    Some(column.into_any_element())
}

fn loot_section(
    page: &super::State,
    run: &Run,
    mut holders: Vec<Holder>,
    pending: PendingLoot,
    rewards: impl IntoElement,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let column = kit::v_flex().gap(theme::XS);
    if holders.is_empty() {
        return column.child(rewards);
    }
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
    let mut column = column.child(heading).child(rewards);
    let mut kept = Vec::new();
    holders.sort_by_key(|holder| !holder.open);
    for holder in &holders {
        // Keep the original line numbers: each Roll and its Undo belong to one place.
        let (awarded, carried): (Vec<_>, Vec<_>) = run
            .loot_lines(holder)
            .enumerate()
            .partition(|(at, _)| holder.awards(run.state(), *at));
        let mut list = |lines| {
            kit::v_flex()
                .gap(theme::XS)
                .child(kit::text(Type::Strong, colors().text, holder.name.clone()))
                .child(loot_list(holder, lines, cx))
                .child(kit::gap(theme::S))
        };
        if !awarded.is_empty() {
            column = column.child(list(awarded));
        }
        if !carried.is_empty() {
            kept.push(list(carried));
        }
    }
    let standing = (!kept.is_empty()).then(|| {
        let (one, many) = ("creature still carries loot", "creatures still carry loot");
        let title = crate::design::count(kept.len(), one, many);
        let words = "Only rolled items go into Copy loot and Add rewards. Standing creatures keep the rest.";
        let inner = kit::v_flex().gap(theme::XS).child(kit::secondary_text(words));
        kit::Section::new("run-loot-standing", title, false).child(inner.children(kept))
    });
    column.children(standing).child(kit::gap(theme::M))
}
