//! The selected object. Actions use the same ListAction and guards as keyboard commands.
use super::*;
use splat_encounters_ui::encounters::model::Preview;

pub(super) fn pane(
    root: &mut SplatRoot,
    ledger: &Ledger,
    slot: Option<Slot>,
    scroll: &gpui::ScrollHandle,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Pane {
    let page = &root.app.encounters;
    let pane = kit::Pane::new("encounter-details").flush().scroll(scroll);
    let mut body = kit::v_flex().w_full();
    let c = colors();
    let title = |name: &str, context: &str| {
        kit::v_flex()
            .child(kit::heading(kit::Heading::Name(name), true))
            .child(kit::text(Type::Body, c.muted, context.to_owned()))
    };
    let actions = || kit::flex_row().items_center().flex_wrap().gap(S).py(M);
    let preview = match slot {
        Some(Slot::ReadyRow(i)) => {
            let row = &ledger.ready[i];
            let mut line = actions()
                .child(
                    kit::Button::primary(
                        ElementId::Name(format!("start:{}", row.note.path()).into()),
                        "Start fight",
                    )
                    .icon(icons::RUN)
                    .key(super::LedgerKey::Start.hint())
                    .blocked(row.start_blocked)
                    .on_click(act(cx, ListAction::Run(row.note.path().to_owned()))),
                )
                .child(edit(row.note.path(), cx).key(super::LedgerKey::Edit.hint()));
            if row.go_to_run {
                line = line.child(
                    kit::Button::quiet("ledger-back-to-run", crate::encounters::BACK_TO_FIGHT)
                        .on_click(act(cx, ListAction::BackToRun)),
                );
            }
            line = line.child(more(row.note.path(), &row.name, ready_more(row), cx));
            let mut context = row
                .form
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<String>();
            if context.is_empty() {
                context = row.detail.clone();
            }
            body = body.child(title(&row.name, &context)).child(line);
            if let Some(words) = row.short_reason.or(row.start_blocked) {
                body = body.child(reason(words)).child(kit::gap(S));
            }
            if !row.plans.is_empty() {
                body = body.child(plan_links(&row.plans, cx));
            }
            page.ledger_preview(row.note.path())
        }
        Some(Slot::Run(i)) => {
            let row = &ledger.in_progress[i];
            let mut line = actions().child(resume(row, "detail-resume", cx));
            if let Some(path) = &row.edit {
                line = line.child(edit(path, cx));
            }
            body = body
                .child(title(&row.name, &row.detail))
                .child(line.child(more(
                    &row.path.to_string_lossy(),
                    &row.name,
                    run_items(row),
                    cx,
                )));
            let note = row
                .edit
                .as_deref()
                .and_then(|path| page.ledger_preview(path));
            if note.is_some() {
                body = body.child(kit::heading(
                    kit::Heading::Section("Encounter preparation"),
                    true,
                ));
            }
            note
        }
        Some(Slot::Group(set, i)) => {
            let group = &ledger.groups[set];
            let row = &group.rows[i];
            body = body
                .child(title(&row.name, &group.title))
                .child(
                    actions()
                        .child(
                            kit::Button::secondary("ledger-edit-group", "Edit group")
                                .icon(icons::EDIT)
                                .blocked(row.blocked)
                                .on_click(act(
                                    cx,
                                    ListAction::OpenGroup(row.note.path().to_owned()),
                                )),
                        )
                        .child(more(row.note.path(), &row.name, group_more(row), cx)),
                )
                .child(kit::text(Type::Body, c.muted, row.detail.clone()))
                .child(faults(row, cx))
                .child(kit::gap(S));
            page.ledger_preview(row.note.path())
        }
        Some(Slot::Past(session, i)) => {
            let (session, runs) = &ledger.history.sessions[session];
            let row = &runs[i];
            let more_words = if row.read.is_some() {
                "Hide log and rewards"
            } else {
                "Show log and rewards"
            };
            let mut line = actions().child(
                kit::Button::secondary(
                    ElementId::Name(format!("history-open:{}", row.path.display()).into()),
                    "Log and rewards",
                )
                .selected(row.read.is_some())
                .name(more_words)
                .hint(more_words)
                .on_click(act(cx, ListAction::ReadHistory(row.path.clone()))),
            );
            if let Some((path, blocked)) = &row.template {
                line = line.child(
                    kit::Button::quiet("history-start", crate::encounters::START_ANOTHER_FIGHT)
                        .blocked(*blocked)
                        .on_click(act(cx, ListAction::Run(path.clone()))),
                );
            }
            body = body.child(title(&row.name, session)).child(line.child(more(
                &row.path.to_string_lossy(),
                &row.name,
                past_more(row),
                cx,
            )));
            if let Some((path, Some(words))) = row.template.as_ref() {
                body = body.child(
                    kit::wrapping_row()
                        .gap_x(S)
                        .items_center()
                        .child(reason(format!("You cannot start another fight. {words}")))
                        .child(edit(path, cx)),
                );
            }
            let recap = root
                .pages
                .encounters
                .history_recap
                .as_ref()
                .map(|kept| &kept.read);
            if let Some(Err(error)) = recap {
                body = body.child(kit::Message::new(kit::Tone::Warning, error.clone()).small());
            }
            if let Some(read) = row
                .read
                .as_ref()
                .or_else(|| recap.and_then(|result| result.as_ref().ok()))
            {
                let names = read
                    .rows
                    .iter()
                    .map(|row| kit::measure::width(window, Type::Body, &row.name))
                    .fold(Pixels::ZERO, Pixels::max)
                    .ceil()
                    .min(theme::PANEL_MIN_WIDTH * 0.45);
                body = body.child(read_run(read, row, names, cx));
                if row.read.is_some() {
                    let run = page.run().filter(|run| run.id() == read.id);
                    let rewards = page.history_rewards(read.id);
                    if let Some(rewards) = rewards {
                        let xp = rewards.xp_words();
                        let text = std::iter::once(xp.clone())
                            .chain(rewards.loot.iter().map(|line| format!("- {line}")))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let owner = (read.id, text);
                        let copied = root
                            .pages
                            .encounters
                            .copied_rewards
                            .as_ref()
                            .and_then(kit::Copied::owner)
                            == Some(&owner);
                        let copy = kit::Button::quiet("history-copy-rewards", "Copy rewards")
                            .density(Density::Read)
                            .icon(icons::COPY)
                            .copied(copied)
                            .on_click(cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                                root.pages.encounters.copied_rewards = Some(kit::Copied::write(
                                    owner.clone(),
                                    owner.1.clone(),
                                    window,
                                    cx,
                                ));
                                cx.notify();
                            }));
                        body = body
                            .child(
                                kit::wrapping_row()
                                    .gap(S)
                                    .child(kit::group_heading("Fight rewards", 0, false))
                                    .child(copy),
                            )
                            .child(kit::body_text(xp))
                            .children(rewards.loot.iter().enumerate().map(|(at, line)| {
                                crate::gui::pages::run::loot_line(
                                    ElementId::Name(format!("history-loot-{at}").into()),
                                    "•",
                                    line,
                                    None,
                                    cx,
                                )
                            }))
                            .child(kit::gap(S));
                    }
                    body = body.children(crate::gui::pages::run::reward_row(
                        &mut root.app.sessions,
                        &mut root.app.timeline,
                        read.id,
                        run,
                        rewards.map(|rewards| (session.as_str(), rewards)),
                        cx,
                    ));
                    // Keep the recap and Continue in place. Rewards must be
                    // reachable without walking the entire combat log.
                    body = body.child(kit::group_heading("Combat log", 0, false));
                    for line in &read.log {
                        body = body.child(reason(line.clone()));
                    }
                }
            }
            None
        }
        _ => {
            return pane.child(reason(
                "Select an encounter, group or fight to see its details.",
            ));
        }
    };
    if let Some(preview) = preview {
        body = body.child(
            preparation(
                preview,
                scroll,
                root.pages.encounters.loot_source.as_ref(),
                cx,
            )
            .pr(XS),
        );
    }
    pane.child(body.child(kit::gap(L)))
}

/// Keep the same first three sessions as the badge. Build the rest only on request.
fn plan_links(plans: &Arc<[(u32, uuid::Uuid)]>, cx: &mut Context<SplatRoot>) -> Div {
    let visit: kit::OnSelect<uuid::Uuid> =
        Rc::new(cx.listener(|root: &mut SplatRoot, id: &uuid::Uuid, _, cx| {
            root.app.sessions.open(*id);
            root.show_page(crate::Page::Sessions, cx);
        }));
    let open = move |id: uuid::Uuid| {
        let visit = visit.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| visit(&id, window, cx)
    };
    let mut line = kit::wrapping_row()
        .items_center()
        .gap_x(S)
        .pb(S)
        .child(reason("Planned in"));
    for &(number, id) in plans.iter().take(3) {
        line = line.child(
            kit::Link::new(
                ElementId::Name(format!("planned-{id}").into()),
                format!("Session {number}"),
            )
            .small()
            .on_click(open(id)),
        );
    }
    if plans.len() > 3 {
        let plans = plans.clone();
        let button = kit::Button::quiet("show-other-plans", format!("{} more", plans.len() - 3))
            .density(Density::Read);
        line = line.child(
            kit::MenuButton::new("other-plans", button).items_when_open(move || {
                plans[3..]
                    .iter()
                    .map(|&(number, id)| {
                        kit::MenuItem::keyed(id.to_string(), format!("Session {number}"))
                            .on_click(open(id))
                    })
                    .collect()
            }),
        );
    }
    line
}

fn edit(path: &str, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("ledger-edit", "Edit encounter")
        .name("Edit selected encounter")
        .icon(icons::EDIT)
        .on_click(act(cx, ListAction::Edit(path.to_owned())))
}

fn more(path: &str, name: &str, items: Vec<RowItem>, cx: &mut Context<SplatRoot>) -> Div {
    row_menu(
        ElementId::Name(format!("details-menu:{path}").into()),
        name,
        menu_items(items, cx),
    )
}

/// Give each side a column when the pane has room.
fn preparation(
    preview: &Preview,
    scroll: &gpui::ScrollHandle,
    source: Option<&(ElementId, Rc<std::cell::Cell<gpui::Size<Pixels>>>)>,
    cx: &mut Context<SplatRoot>,
) -> Div {
    use splat_content::content::loot::{Loot, parts};
    let mut next = 0;
    let mut reward = |line: &str, cx: &mut Context<SplatRoot>| {
        next += 1;
        let id = ElementId::Name(format!("ledger-loot-{next}").into());
        match Loot::parse(line) {
            Loot::Roll { .. } => reason(splat_encounters_ui::loot_editor::plain(line)),
            Loot::Text(text) => {
                let selected = source.filter(|(key, _)| *key == id);
                let mut reward = super::super::loot::items::ledger_reward(id, &text, cx)
                    .max_w(theme::READER_MEASURE);
                if let Some((_, size)) = selected {
                    let size = size.clone();
                    let scroll = scroll.clone();
                    reward = reward.child(kit::on_prepaint(move |bounds, window, cx| {
                        if size.replace(scroll.bounds().size) != scroll.bounds().size {
                            kit::reveal::ask(bounds, kit::reveal::Align::Least, window, cx);
                        }
                    }));
                }
                reward
            }
        }
    };
    let c = colors();
    let mut body = kit::v_flex().child(kit::rule());
    let stat = |ty, words: String| {
        kit::text(ty, c.muted, words)
            .text_right()
            .w(XXL)
            .flex_none()
    };
    let value = |number: Option<i64>| {
        number
            .map(|value| value.to_string())
            .unwrap_or_else(|| "—".into())
    };
    let mut sides = kit::flex_row().flex_wrap().gap_x(L);
    let mut index = 0;
    for side in preview.roster.chunk_by(|a, b| a.1.side == b.1.side) {
        let hp_width = if side.iter().any(|(_, member)| {
            member
                .hp
                .as_ref()
                .is_some_and(|hp| hp.contains(['/', '+']) || hp.ends_with(" max"))
        }) {
            XXL * 2.5
        } else {
            XXL
        };
        let has_cr = side.iter().any(|(_, member)| member.cr.is_some());
        let mut body = kit::v_flex()
            .flex_1()
            .min_w(theme::PANEL_MIN_WIDTH - L * 3.0)
            .max_w(theme::READER_MEASURE);
        let count = side.iter().map(|(count, _)| *count as usize).sum();
        body = body.child(
            kit::h_flex()
                .gap(XS)
                .pt(M)
                .pb(XS)
                .child(kit::label(side[0].1.side.clone(), count).flex_1().min_w_0())
                .children(has_cr.then(|| stat(Type::Label, "CR".into())))
                .child(stat(Type::Label, "HP".into()).w(hp_width))
                .child(stat(Type::Label, "AC".into())),
        );
        for (count, member) in side {
            let name = member.counted_name(*count);
            index += 1;
            let label = match member.creature {
                Some(id) => super::super::editor::creature_link(
                    ElementId::Name(format!("prepared-creature:{index}").into()),
                    name,
                    id,
                    cx,
                )
                .wrap()
                .into_any_element(),
                None => kit::text(Type::Body, c.text, name).into_any_element(),
            };
            body =
                body.child(
                    kit::h_flex()
                        .gap(XS)
                        .min_h(theme::MIN_TARGET)
                        .child(div().flex_1().min_w_0().child(label))
                        .children(has_cr.then(|| {
                            stat(Type::Body, member.cr.clone().unwrap_or_else(|| "—".into()))
                        }))
                        .child(
                            stat(Type::Body, member.hp.clone().unwrap_or_else(|| "—".into()))
                                .w(hp_width),
                        )
                        .child(stat(Type::Body, value(member.ac))),
                );
            if let Some(note) = &member.note {
                body = body.child(reason(note.clone()));
            }
            if let Some(loot) = &member.loot {
                for line in parts(loot) {
                    body = body.child(
                        kit::h_flex()
                            .gap(S)
                            .child(reason("Loot"))
                            .child(reward(&line, cx)),
                    );
                }
            }
        }
        sides = sides.child(body);
    }
    body = body.child(sides);
    if !preview.notes.is_empty() {
        body = body
            .child(kit::group_heading("Read-aloud and notes", 0, false))
            .child(
                kit::Markdown::new("ledger-notes", preview.notes.clone())
                    .read_note()
                    .document(preview.file.clone())
                    .compact()
                    .jump_in(scroll),
            );
    }
    if !preview.loot.is_empty() {
        body = body
            .child(kit::group_heading("Loot", preview.loot.len(), false))
            .children(
                preview
                    .loot
                    .iter()
                    .map(|item| kit::h_flex().child(reward(item, cx))),
            );
    }
    body
}

fn faults(row: &GroupRow, cx: &mut Context<SplatRoot>) -> Div {
    let key = row.note.path();
    let mut block = kit::v_flex();
    if let Some(warning) = row.warning {
        block = block.child(reason(warning));
    }
    for (index, (fault, packages)) in row.faults.iter().enumerate() {
        if !*packages {
            block = block.child(kit::Message::new(fault.tone, fault.words.clone()).small());
            continue;
        }
        // The list fits a fault's single repair beside its words, as a framed button
        // (`BodyMessage::row_repair`); it wraps under them only when the line has no room.
        block = block.child(
            kit::flex_row()
                .mt(XS)
                .flex_wrap()
                .items_center()
                .gap(S)
                .child(
                    div()
                        .min_w_0()
                        .child(kit::Message::new(fault.tone, fault.words.clone()).small()),
                )
                .child(
                    kit::Button::secondary(
                        ElementId::Name(format!("group-fault:{key}:{index}").into()),
                        "Open Campaign packages",
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, move |root| {
                        root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                    })),
                ),
        );
    }
    for problem in &row.problems {
        block = block.child(kit::Message::new(kit::Tone::Warning, problem.clone()).small());
    }
    block
}

/// An ended fight read in place (`list::history_summary`).
fn read_run(read: &ReadRun, row: &PastRow, names: Pixels, cx: &mut Context<SplatRoot>) -> Div {
    let c = colors();
    let key = row.path.to_string_lossy().to_string();
    let mut block = kit::v_flex()
        .child(
            kit::flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                .child(kit::status(&kit::Status::new(
                    icons::READ_ONLY,
                    "Read-only",
                    c.document.read_only,
                )))
                .child(kit::secondary_text(read.end_reason.clone())),
        )
        .child(kit::gap(S));
    block = match &read.not_last {
        Some(words) => block.child(reason(words.clone())),
        None => block.child(
            div().flex().child(
                kit::Button::secondary(
                    ElementId::Name(format!("continue:{key}").into()),
                    "Continue fight",
                )
                .icon(icons::RUN)
                .blocked(read.continue_blocked)
                .on_click(act(cx, ListAction::ContinueFight(row.path.clone()))),
            ),
        ),
    };
    block = block.child(kit::group_heading("Final state", 0, false));
    for final_row in &read.rows {
        let mut values = kit::flex_row()
            .flex_wrap()
            .items_baseline()
            .gap(M)
            .ty(Type::Small)
            .child(div().text_color(c.text).child(final_row.hp.clone()));
        if let Some(temp) = &final_row.temp {
            values = values.child(div().text_color(c.hp.temp).child(temp.clone()));
        }
        if !final_row.rest.is_empty() {
            let mut rest = kit::flex_row().flex_wrap().items_baseline();
            for (index, (words, color)) in final_row.rest.iter().enumerate() {
                if index > 0 {
                    rest = rest.child(div().text_color(c.muted).child(" · "));
                }
                rest = rest.child(
                    div()
                        .text_color(crate::gui::theme::color(*color))
                        .child(words.clone()),
                );
            }
            values = values.child(rest);
        }
        block = block.child(
            kit::flex_row()
                .items_baseline()
                .gap(M)
                .child(
                    div()
                        .w(names)
                        .flex_none()
                        .child(kit::body_text(final_row.name.clone())),
                )
                .child(values.flex_1().min_w_0()),
        );
    }
    block
}
