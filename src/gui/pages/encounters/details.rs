//! The details of the chosen row of the list.

use super::list::act;
use super::*;
use crate::encounter_run::loot::Rewards;
use crate::encounters::{BACK_TO_FIGHT, RESUME_FIGHT, START_ANOTHER_FIGHT};
use crate::gui::theme::{
    self, Density, HAIRLINE_WIDTH, L, M, MIN_TARGET, PANEL_MIN_WIDTH, READER_MEASURE, TypeExt, XXL,
};
use splat_content::content::loot::{Loot, parts};
use splat_encounters_ui::encounters::{
    ItemKey, ListAction, ListRow, Participant, Preview, ReadRun, RowKind,
};

#[derive(Default)]
pub(super) struct State {
    scroll: gpui::ScrollHandle,
    shown: Option<String>,
    /// The played fight whose log and rewards are open, by row.
    log_of: Option<String>,
    read: Option<(Fight, Result<ReadRun, String>)>,
    copied: Option<kit::Copied<Uuid>>,
}

/// A row, and the read of the run files it came from.
type Fight = (String, crate::design::memo::Revision);

impl State {
    pub(super) fn show_log(&mut self, row: &str) {
        self.log_of = Some(row.to_owned());
    }
}

pub(super) fn pane(
    root: &mut SplatRoot,
    row: Option<&ListRow>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Pane {
    let state = &mut root.pages.encounters.list.details;
    let shown = row.map(|row| row.id.clone());
    if state.shown != shown {
        state.shown = shown;
        state.scroll = gpui::ScrollHandle::new();
    }
    let scroll = state.scroll.clone();
    let pane = kit::Pane::new("encounter-details").flush().scroll(&scroll);
    let past = matches!(
        row,
        Some(ListRow {
            kind: RowKind::Past { .. },
            ..
        })
    );
    if !past {
        root.app.encounters.show_history(None);
    }
    let Some(row) = row else {
        let words = "Select an encounter, group or fight to see its details.";
        return pane.child(kit::secondary_text(words));
    };
    let path = row.id.split_once(':').map_or("", |(_, path)| path);
    let mut body = kit::v_flex().w_full();
    let mut preview = None;
    match &row.kind {
        RowKind::Unread(_) => {}
        RowKind::Draft { .. } => {
            let buttons = row.items.iter().enumerate().map(|(at, item)| {
                let id = name_id(format!("{}:{at}", row.id));
                let button = if at == 0 {
                    kit::Button::primary(id, item.words)
                } else {
                    kit::Button::quiet(id, item.words)
                };
                button
                    .key(list::key_words(item.key.expect("draft action")))
                    .blocked(item.blocked.clone())
                    .on_click(act(cx, item.action.clone()))
            });
            body = body
                .child(title(&row.name, &row.detail))
                .child(actions().children(buttons))
                .children(
                    row.items
                        .iter()
                        .filter_map(|item| item.blocked.clone().map(kit::secondary_text)),
                );
        }
        RowKind::Ready {
            context,
            reason,
            open,
            plans,
            ..
        } => {
            let start = kit::Button::primary(name_id(format!("start:{path}")), "Start fight")
                .icon(icons::RUN)
                .key(list::key_words(ItemKey::Start))
                .blocked(row.start_blocked())
                .on_click(act(cx, ListAction::Run(path.to_owned())));
            let back = open.then(|| {
                kit::Button::quiet("ledger-back-to-run", BACK_TO_FIGHT)
                    .on_click(act(cx, ListAction::BackToRun))
            });
            let edit = edit(path, cx).key(list::key_words(ItemKey::Enter));
            let more = more(root, row, &["Start fight", "Edit encounter"], cx);
            let line = actions()
                .child(start)
                .child(edit)
                .children(back)
                .child(more);
            body = body.child(title(&row.name, context)).child(line);
            if let Some(words) = reason.map(str::to_owned).or_else(|| row.start_blocked()) {
                body = body.child(kit::secondary_text(words)).child(kit::gap(S));
            }
            if !plans.is_empty() {
                body = body.child(plan_links(plans, cx));
            }
            preview = Some(path);
        }
        RowKind::Run {
            encounter,
            blocked,
            open,
            ..
        } => {
            let line = actions().child(resume(row, true, cx));
            let line = line.children(encounter.as_ref().map(|path| edit(path, cx)));
            body = body.child(title(&row.name, &row.detail));
            body = body.child(line.child(more(root, row, &[], cx)));
            if open.is_none()
                && let Some(why) = blocked
            {
                body = body.child(kit::secondary_text(why.clone()));
            }
            if encounter.is_some() {
                let heading = "Encounter preparation";
                body = body.child(kit::heading(theme::Type::Section, heading, true));
            }
            preview = encounter.as_deref();
        }
        RowKind::Group {
            warning,
            faults,
            problems,
            ..
        } => {
            let edit = kit::Button::secondary("ledger-edit-group", "Edit group")
                .icon(icons::EDIT)
                .on_click(act(cx, ListAction::OpenGroup(path.to_owned())));
            let edit = actions()
                .child(edit)
                .child(more(root, row, &["Edit group"], cx));
            let faults = faults
                .iter()
                .enumerate()
                .map(|(at, (words, tone, packages))| {
                    let message = kit::Message::new(*tone, words.clone()).small();
                    if !packages {
                        return message;
                    }
                    let id = name_id(format!("group-fault:{path}:{at}"));
                    message.action(open_packages(id, cx))
                });
            let problems = problems
                .iter()
                .map(|words| kit::Message::new(kit::Tone::Warning, words.clone()).small());
            body = body
                .child(title(&row.name, &row.under))
                .child(edit)
                .child(kit::text(Type::Body, colors().muted, row.detail.clone()))
                .children(warning.map(kit::secondary_text))
                .children(faults)
                .children(problems)
                .child(kit::gap(S));
            preview = Some(path);
        }
        RowKind::Past { .. } => body = past_fight(root, row, body, window, cx),
    }
    let preview = preview.and_then(|path| root.app.encounters.preview(path));
    let preview = preview.map(|preview| preparation(preview, &scroll, cx).pr(XS));
    pane.child(body.children(preview).child(kit::gap(L)))
}

fn title(name: &str, context: &str) -> Div {
    kit::v_flex()
        .child(kit::heading(theme::Type::Display, name.to_owned(), true))
        .child(kit::text(Type::Body, colors().muted, context.to_owned()))
}

fn actions() -> Div {
    kit::flex_row().items_center().flex_wrap().gap(S).py(M)
}

fn edit(path: &str, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::quiet("ledger-edit", "Edit encounter")
        .name("Edit selected encounter")
        .icon(icons::EDIT)
        .on_click(act(cx, ListAction::Edit(path.to_owned())))
}

fn more(root: &SplatRoot, row: &ListRow, shown: &[&str], cx: &mut Context<SplatRoot>) -> Div {
    let path = row.id.split_once(':').map_or("", |(_, path)| path);
    list::menu(root, format!("details-menu:{path}"), row, shown, cx)
}

/// Resume of a saved fight, or the way back to the open one.
pub(super) fn resume(row: &ListRow, detail: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let RowKind::Run {
        target,
        open,
        blocked,
        ..
    } = &row.kind
    else {
        return div().into_any_element();
    };
    let part = if detail { "detail-resume" } else { "resume" };
    let path = target.path.display();
    let button = |id: String, words| {
        if detail {
            kit::Button::primary(name_id(id), words)
        } else {
            kit::Button::secondary(name_id(id), words)
        }
    };
    if let Some(state) = open {
        let status = kit::Status::new(icons::RUN, state.clone(), colors().muted);
        return kit::status_link(name_id(format!("{part}-open:{path}")), status)
            .on_click(act(cx, ListAction::BackToRun))
            .into_any_element();
    }
    button(format!("{part}:{path}"), RESUME_FIGHT)
        .name(format!("{RESUME_FIGHT}, {}, {}", row.name, row.detail))
        .icon(icons::RUN)
        .blocked(blocked.clone())
        .on_click(act(cx, ListAction::Resume(target.clone())))
        .into_any_element()
}

fn plan_links(plans: &std::sync::Arc<[(String, Uuid)]>, cx: &mut Context<SplatRoot>) -> Div {
    let open = |id: Uuid| {
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            root.app.sessions.open(id);
            root.show_page(crate::Page::Sessions, cx);
        }
    };
    let links = plans.iter().take(3).map(|(label, id)| {
        let open = open(*id);
        kit::Link::new(name_id(format!("planned-{id}")), label.clone())
            .small()
            .wrap()
            .on_click(cx.listener(move |root, _, _, cx| open(root, cx)))
    });
    let links: Vec<_> = links.collect();
    let others = (plans.len() > 3).then(|| {
        let words = format!("{} more", plans.len() - 3);
        let button = kit::Button::quiet("show-other-plans", words).density(Density::Read);
        let plans = std::sync::Arc::clone(plans);
        let entity = cx.entity();
        kit::MenuButton::new("other-plans", button).items_when_open(move || {
            let items = plans[3..].iter().map(|(label, id)| {
                let (open, entity) = (open(*id), entity.clone());
                kit::MenuItem::keyed(id.to_string(), label.clone())
                    .on_click(move |_, _, app| entity.update(app, |root, cx| open(root, cx)))
            });
            items.collect()
        })
    });
    kit::wrapping_row()
        .items_center()
        .gap_x(S)
        .pb(S)
        .child(kit::secondary_text("Planned in"))
        .children(links)
        .children(others)
}

fn open_packages(id: ElementId, cx: &mut Context<SplatRoot>) -> kit::Button {
    kit::Button::secondary(id, "Open Campaign packages")
        .density(Density::Read)
        .on_click(app_act(cx, |app| {
            app.open_campaign(crate::CampaignTab::Packages)
        }))
}

fn past_fight(
    root: &mut SplatRoot,
    row: &ListRow,
    mut body: Div,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Div {
    let RowKind::Past {
        target,
        encounter,
        blocked,
        ..
    } = &row.kind
    else {
        return body;
    };
    let path = target.path.display();
    let state = &mut root.pages.encounters.list.details;
    let log = state.log_of.as_ref() == Some(&row.id);
    let words = if log {
        "Hide log and rewards"
    } else {
        "Show log and rewards"
    };
    let id = row.id.clone();
    let toggle = move |root: &mut SplatRoot| {
        let log = &mut root.pages.encounters.list.details.log_of;
        *log = (!log.as_ref().is_some_and(|shown| *shown == id)).then(|| id.clone());
    };
    let toggle = kit::Button::secondary(name_id(format!("history-open:{path}")), "Log and rewards")
        .selected(log)
        .name(words)
        .hint(words)
        .on_click(kit::clicked(cx, toggle));
    let another = row
        .items
        .iter()
        .find(|item| matches!(item.action, ListAction::Run(_)));
    let start = another.map(|item| {
        kit::Button::quiet("history-start", item.words)
            .blocked(item.blocked.clone())
            .on_click(act(cx, item.action.clone()))
    });
    let more = more(root, row, &[START_ANOTHER_FIGHT], cx);
    body = body
        .child(title(&row.name, &row.under))
        .child(actions().child(toggle).children(start).child(more));
    if let (Some(path), Some(words)) = (encounter, another.and_then(|item| item.blocked.as_ref())) {
        let words = format!("You cannot start another fight. {words}");
        let line = kit::wrapping_row().gap_x(S).items_center();
        body = body.child(line.child(kit::secondary_text(words)).child(edit(path, cx)));
    }
    let Some(active) = root.app.campaigns.active_campaign() else {
        return body;
    };
    let page = &mut root.app.encounters;
    let state = &mut root.pages.encounters.list.details;
    let key = (row.id.clone(), page.saved_runs_revision());
    let kept = state.read.take().filter(|(old, _)| *old == key);
    let kept = kept.unwrap_or_else(|| (key, page.read_fight(target, &active)));
    let read = match &state.read.insert(kept).1 {
        Ok(read) => read,
        Err(error) => {
            return body.child(kit::Message::new(kit::Tone::Warning, error.clone()).small());
        }
    };
    let status = kit::Status::new(icons::READ_ONLY, "Read-only", colors().document.read_only);
    let status = kit::flex_row()
        .flex_wrap()
        .items_baseline()
        .gap(S)
        .child(kit::status(&status))
        .child(kit::secondary_text(read.end_reason.clone()));
    body = body.child(status).child(kit::gap(S));
    body = body.child(match page.show_history(Some(read.id)) {
        Some(words) => kit::secondary_text(words),
        None => div().flex().child(
            kit::Button::secondary(name_id(format!("continue:{path}")), "Continue fight")
                .icon(icons::RUN)
                .blocked(*blocked)
                .on_click(act(cx, ListAction::ContinueFight(target.clone()))),
        ),
    });
    body = body.child(final_state(read, window));
    if !log {
        return body;
    }
    let copied = state.copied.as_ref().and_then(kit::Copied::owner) == Some(&read.id);
    body = body.child(rewards(read.id, &read.rewards, copied, cx));
    let run = page.run().filter(|run| run.id() == read.id);
    body.children(crate::gui::pages::run::reward_row(
        &mut root.app.sessions,
        &mut root.app.timeline,
        read.id,
        run,
        Some((row.under.as_str(), &read.rewards, target)),
        cx,
    ))
    .child(kit::group_heading("Combat log", 0, false))
    .children(read.log.iter().cloned().map(kit::secondary_text))
}

fn final_state(read: &ReadRun, window: &Window) -> Div {
    let c = colors();
    let names = read.rows.iter();
    let names = names.map(|row| kit::measure::width(window, Type::Body, &row.name));
    let names = names
        .fold(Pixels::ZERO, Pixels::max)
        .ceil()
        .min(PANEL_MIN_WIDTH * 0.45);
    let rows = read.rows.iter().map(|row| {
        let word = |(at, (words, color)): (usize, &(String, crate::design::Color))| {
            let dot = (at > 0).then(|| div().text_color(c.muted).child(" · "));
            let words = div().text_color(theme::color(*color)).child(words.clone());
            kit::flex_row().children(dot).child(words)
        };
        let rest = kit::flex_row().flex_wrap().items_baseline();
        let rest = rest.children(row.rest.iter().enumerate().map(word));
        let temporary = row.temp.clone();
        let values = kit::flex_row()
            .flex_wrap()
            .items_baseline()
            .gap(M)
            .ty(Type::Small)
            .flex_1()
            .min_w_0()
            .child(div().text_color(c.text).child(row.hp.clone()))
            .children(temporary.map(|words| div().text_color(c.hp.temp).child(words)))
            .child(rest);
        let name = kit::body_text(row.name.clone());
        kit::flex_row()
            .items_baseline()
            .gap(M)
            .child(div().w(names).flex_none().child(name))
            .child(values)
    });
    kit::v_flex()
        .child(kit::group_heading("Final state", 0, false))
        .children(rows)
}

fn rewards(run: Uuid, rewards: &Rewards, copied: bool, cx: &mut Context<SplatRoot>) -> Div {
    let text = rewards.copy_text();
    let copy = cx.listener(move |root: &mut SplatRoot, _, window, cx| {
        let copied = kit::Copied::write(run, text.clone(), window, cx);
        root.pages.encounters.list.details.copied = Some(copied);
        cx.notify();
    });
    let copy = kit::Button::quiet("history-copy-rewards", "Copy rewards")
        .density(Density::Read)
        .icon(icons::COPY)
        .copied(copied)
        .on_click(copy);
    let loot = rewards.loot.iter().enumerate().map(|(at, line)| {
        let id = name_id(format!("history-loot-{at}"));
        crate::gui::pages::run::loot_line(id, "•", line, None, cx)
    });
    let loot: Vec<_> = loot.collect();
    let heading = kit::wrapping_row()
        .gap(S)
        .child(kit::group_heading("Fight rewards", 0, false))
        .child(copy);
    kit::v_flex()
        .child(heading)
        .child(kit::body_text(rewards.xp_words()))
        .children(loot)
        .child(kit::gap(S))
}

/// What the encounter or the group holds.
fn preparation(preview: &Preview, scroll: &gpui::ScrollHandle, cx: &mut Context<SplatRoot>) -> Div {
    let mut given = 0;
    let mut reward = |line: &str, cx: &mut Context<SplatRoot>| match Loot::parse(line) {
        Loot::Roll { .. } => kit::secondary_text(splat_encounters_ui::loot_editor::plain(line)),
        Loot::Text(text) => {
            given += 1;
            let id = name_id(format!("ledger-loot-{given}"));
            loot::counted(id, &text, cx).max_w(READER_MEASURE)
        }
    };
    let mut creature = 0;
    // The left edge of the viewport hides the first rule on each wrapped line.
    let mut sides = kit::flex_row().flex_wrap().gap_x(L).ml(-L);
    for side in preview.roster.chunk_by(|a, b| a.1.side == b.1.side) {
        let long = |hp: &String| hp.contains(['/', '+']) || hp.ends_with(" max");
        let long = side
            .iter()
            .any(|(_, member)| member.hp.as_ref().is_some_and(long));
        let hp_width = if long { XXL * 2.5 } else { XXL };
        let has_cr = side.iter().any(|(_, member)| member.cr.is_some());
        let stats = |ty: Type, [cr, hp, ac]: [String; 3]| {
            let stat = |words: String| {
                kit::text(ty, colors().muted, words)
                    .text_right()
                    .flex_none()
            };
            kit::h_flex()
                .flex_none()
                .gap(XS)
                .children(has_cr.then(|| stat(cr).w(XXL)))
                .child(stat(hp).w(hp_width))
                .child(stat(ac).w(XXL))
        };
        let count = side.iter().map(|(count, _)| *count as usize).sum();
        let names = stats(Type::Label, ["CR", "HP", "AC"].map(str::to_owned));
        let label = kit::label(side[0].1.side.clone(), count).flex_1().min_w_0();
        let mut column = kit::v_flex()
            .flex_1()
            .min_w(PANEL_MIN_WIDTH - L * 2.0)
            .max_w(READER_MEASURE + L)
            .border_l(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .pl(L - HAIRLINE_WIDTH)
            .child(kit::h_flex().gap(XS).pt(M).pb(XS).child(label).child(names));
        for (count, member) in side {
            creature += 1;
            let name = member.counted_name(*count);
            let label = match member.creature {
                Some(id) => {
                    let at = name_id(format!("prepared-creature:{creature}"));
                    finder::creature_link(at, name, id, cx)
                        .wrap()
                        .into_any_element()
                }
                None => kit::body_text(name).into_any_element(),
            };
            let row = kit::h_flex().gap(XS).min_h(MIN_TARGET);
            let row = row.child(div().flex_1().min_w_0().child(label));
            column = column.child(row.child(stats(Type::Body, numbers(member))));
            column = column.children(member.note.clone().map(kit::secondary_text));
            for line in member.loot.iter().flat_map(|loot| parts(loot)) {
                let line = reward(&line, cx);
                let row = kit::h_flex().gap(S).child(kit::secondary_text("Loot"));
                column = column.child(row.child(line));
            }
        }
        sides = sides.child(column);
    }
    let mut body = kit::v_flex()
        .child(kit::rule())
        .child(div().overflow_hidden().child(sides));
    if !preview.notes.is_empty() {
        let notes = kit::Markdown::new("ledger-notes", preview.notes.clone())
            .read_note()
            .document(preview.file.clone())
            .compact()
            .jump_in(scroll);
        body = body
            .child(kit::group_heading("Read-aloud and notes", 0, false))
            .child(notes);
    }
    if !preview.loot.is_empty() {
        body = body.child(kit::group_heading("Loot", preview.loot.len(), false));
        for line in &preview.loot {
            body = body.child(kit::h_flex().child(reward(line, cx)));
        }
    }
    body
}

fn numbers(member: &Participant) -> [String; 3] {
    let ac = member.ac.map(|ac| ac.to_string());
    [member.cr.clone(), member.hp.clone(), ac].map(|stat| stat.unwrap_or_else(|| "—".into()))
}
