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
    let mut body = kit::v_flex().w_full().max_w(theme::READER_MEASURE);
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
                        ElementId::Name(format!("start:{}", row.path).into()),
                        "Start fight",
                    )
                    .icon(icons::RUN)
                    .blocked(row.start_blocked)
                    .on_click(act(cx, ListAction::Run(row.path.clone()))),
                )
                .child(edit(&row.path, cx))
                .child(more(&row.path, &row.name, ready_more(row), cx));
            if row.go_to_run {
                line = line.child(
                    kit::Button::quiet("ledger-back-to-run", "Go to the run")
                        .on_click(act(cx, ListAction::BackToRun)),
                );
            }
            let mut context = row
                .form
                .iter()
                .map(|(text, _)| text.as_str())
                .collect::<String>();
            if context.is_empty() {
                context = row.detail.clone();
            }
            body = body.child(title(&row.name, &context)).child(line);
            if let Some(words) = row.short_reason {
                body = body.child(reason(words)).child(kit::gap(S));
            }
            page.ledger_preview(&row.path)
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
                                .on_click(act(cx, ListAction::OpenGroup(row.path.clone()))),
                        )
                        .child(more(&row.path, &row.name, group_items(row), cx)),
                )
                .child(kit::text(Type::Body, c.muted, row.detail.clone()))
                .child(faults(row, cx))
                .child(kit::gap(S));
            page.ledger_preview(&row.path)
        }
        Some(Slot::Past(session, i)) => {
            let (session, runs) = &ledger.history.sessions[session];
            let row = &runs[i];
            let word = if row.read.is_some() { "Close" } else { "Open" };
            body = body
                .child(title(&row.name, session))
                .child(kit::text(Type::Body, c.muted, row.detail.clone()))
                .child(
                    actions()
                        .child(
                            kit::Button::secondary("ledger-view-run", word)
                                .on_click(act(cx, ListAction::ReadHistory(row.path.clone()))),
                        )
                        .child(more(
                            &row.path.to_string_lossy(),
                            &row.name,
                            past_items(row),
                            cx,
                        )),
                );
            if let Some(read) = &row.read {
                let names = read
                    .rows
                    .iter()
                    .map(|row| kit::measure::width(window, Type::Strong, &row.name))
                    .fold(Pixels::ZERO, Pixels::max)
                    .ceil()
                    .min(theme::PANEL_MIN_WIDTH * 0.45);
                let run = page.run().filter(|run| run.id() == read.id);
                body = body.children(crate::gui::pages::run::reward_row(
                    &mut root.app.sessions,
                    &mut root.app.timeline,
                    read.id,
                    run,
                    Some(session),
                    cx,
                ));
                body = body.child(read_run(read, row, names, cx));
            }
            None
        }
        _ => {
            return pane.child(reason(
                "Select an encounter, group or run to see its details.",
            ));
        }
    };
    if let Some(preview) = preview {
        body = body.child(preparation(preview, scroll, cx).pr(XS));
    }
    pane.child(body.child(kit::gap(L)))
}

fn edit(path: &str, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("ledger-edit", "Edit")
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

/// Each side has its own heading. Adjacent copies with the same statistics share a line.
fn preparation(preview: &Preview, scroll: &gpui::ScrollHandle, cx: &mut Context<SplatRoot>) -> Div {
    use splat_content::content::loot::{Loot, parts};
    let mut next = 0;
    let mut reward = |line: &str| {
        next += 1;
        let id = ElementId::Name(format!("ledger-loot-{next}").into());
        match Loot::parse(line) {
            Loot::Roll { .. } => reason(splat_encounters_ui::loot_editor::plain(line)),
            Loot::Text(text) => super::super::reward(id, &text, cx),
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
    for side in preview.roster.chunk_by(|a, b| a.1.side == b.1.side) {
        let count = side.iter().map(|(count, _)| *count as usize).sum();
        body = body.child(
            kit::h_flex()
                .gap(XS)
                .pt(M)
                .pb(XS)
                .child(kit::label(side[0].1.side.clone(), count).flex_1().min_w_0())
                .child(stat(Type::Label, "CR".into()))
                .child(stat(Type::Label, "HP".into()))
                .child(stat(Type::Label, "AC".into())),
        );
        for (count, member) in side {
            let name = if *count == 1 {
                member.name.clone()
            } else {
                format!("{count} × {}", member.name)
            };
            body = body.child(
                kit::h_flex()
                    .gap(XS)
                    .min_h(theme::MIN_TARGET)
                    .child(kit::text(Type::Body, c.text, name).flex_1().min_w_0())
                    .child(stat(
                        Type::Body,
                        member.cr.clone().unwrap_or_else(|| "—".into()),
                    ))
                    .child(stat(Type::Body, value(member.hp)))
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
                            .child(reward(&line)),
                    );
                }
            }
        }
    }
    if !preview.notes.is_empty() {
        body = body.child(kit::group_heading("DM notes", 0, false)).child(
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
                    .map(|item| kit::h_flex().child(reward(item))),
            );
    }
    body
}

fn faults(row: &GroupRow, cx: &mut Context<SplatRoot>) -> Div {
    let key = &row.path;
    let mut block = kit::v_flex();
    if let Some(warning) = row.warning {
        block = block.child(reason(warning));
    }
    for (index, (fault, packages)) in row.faults.iter().enumerate() {
        let (label, repair): (&str, Repair) = if *packages {
            (
                "Campaign → Packages",
                Box::new(|root: &mut SplatRoot| {
                    root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                }),
            )
        } else {
            let path = row.path.clone();
            (
                "Edit group",
                Box::new(move |root: &mut SplatRoot| {
                    with_page(root, |page, _, active, campaigns| {
                        page.list_act(ListAction::OpenGroup(path.clone()), active, campaigns)
                    });
                }),
            )
        };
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
                        label,
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, move |root| {
                        repair(root);
                    })),
                ),
        );
    }
    for problem in &row.problems {
        block = block.child(kit::Message::new(kit::Tone::Warning, problem.clone()).small());
    }
    block
}

/// A group fault's repair: Campaign → Packages, or the group's editor.
type Repair = Box<dyn Fn(&mut SplatRoot)>;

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
                .child(div().w(names).flex_none().child(kit::text(
                    Type::Strong,
                    c.text,
                    final_row.name.clone(),
                )))
                .child(values.flex_1().min_w_0()),
        );
    }
    block = block.child(kit::group_heading("Combat log", 0, false));
    for line in &read.log {
        block = block.child(reason(line.clone()));
    }
    block
}
