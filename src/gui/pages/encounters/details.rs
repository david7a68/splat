//! The details of the chosen row of the list.

use super::list::act;
use super::*;
use crate::encounter_run::{Carry, loot::Rewards};
use crate::encounters::{BACK_TO_FIGHT, RESUME_FIGHT, START_ANOTHER_FIGHT};
use crate::gui::theme::{
    self, Density, HAIRLINE_WIDTH, L, M, MIN_TARGET, PANEL_MIN_WIDTH, READER_MEASURE, TypeExt, XXL,
};
use splat_content::content::loot::{Loot, parts};
use splat_encounters_ui::encounters::{
    Encounters, FightDetails, FightLine, ItemKey, ListAction, ListRow, Participant, Preview,
    RowKind, Wave,
};

#[derive(Default)]
pub(super) struct State {
    scroll: gpui::ScrollHandle,
    shown: Option<String>,
    /// The played fight whose log and rewards are open, by row.
    log_of: Option<String>,
    read: Option<(Fight, FightDetails)>,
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
    let pane = kit::Pane::new("encounter-details").scroll(&scroll);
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
        let words = match root.pages.encounters.list.search.trim() {
            "" => "Select an encounter, group or fight to see its details.",
            _ => "Change the search to see encounters, groups and fights.",
        };
        let title = "Nothing selected";
        let empty = kit::empty_state(icons::ENCOUNTERS, title, words, None::<AnyElement>);
        return pane.child(empty);
    };
    let path = row.id.split_once(':').map_or("", |(_, path)| path);
    let detail = row.detail();
    let mut body = kit::v_flex().w_full();
    let mut preview = None;
    let mut fold = false;
    let mut joins: &[Wave] = &[];
    match &row.kind {
        RowKind::Unread(_) => {}
        RowKind::Draft { id, summary, .. } => {
            let buttons = row.items.iter().enumerate().map(|(at, item)| {
                let id = name_id(format!("{}:{at}", row.id));
                let button = if at == 0 {
                    kit::Button::primary(id, item.words.clone())
                } else {
                    kit::Button::quiet(id, item.words.clone())
                };
                button
                    .key(list::key_words(item.key.expect("draft action")))
                    .blocked(item.blocked.clone())
                    .on_click(act(cx, item.action.clone()))
            });
            body = body
                .child(title(&row.name, &detail))
                .child(kit::body_text(summary.clone()))
                .child(actions().children(buttons))
                .children(
                    row.items
                        .iter()
                        .filter_map(|item| item.blocked.clone().map(kit::secondary_text)),
                );
            if let Some((file, words)) = root.app.encounters.draft_notes(*id) {
                body = with_notes(body, file, words, &scroll);
            }
        }
        RowKind::Ready {
            context,
            reason,
            open,
            plans,
            waves,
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
            joins = waves;
        }
        RowKind::Run {
            target,
            encounter,
            blocked,
            open,
            ..
        } => {
            let resume = open_state(row, "detail-resume", cx).unwrap_or_else(|| {
                let id = name_id(format!("detail-resume:{}", target.path.display()));
                kit::Button::primary(id, RESUME_FIGHT)
                    .name(format!("{RESUME_FIGHT}, {}, {}", row.name, detail))
                    .icon(icons::RUN)
                    .blocked(blocked.clone())
                    .on_click(act(cx, ListAction::Resume(target.clone())))
                    .into_any_element()
            });
            let line = actions().child(resume);
            let line = line.children(encounter.as_ref().map(|path| edit(path, cx)));
            body = body.child(title(&row.name, &detail));
            body = body.child(line.child(more(root, row, &[], cx)));
            if open.is_none()
                && let Some(why) = blocked
            {
                body = body.child(kit::secondary_text(why.clone()));
            }
            body = body.children(fight_now(root, row, target, window));
            preview = encounter.as_deref();
            fold = true;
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
                .child(kit::text(Type::Body, colors().muted, detail.into_owned()))
                .children(warning.map(kit::secondary_text))
                .children(faults)
                .children(problems)
                .child(kit::gap(S));
            preview = Some(path);
        }
        RowKind::Past { .. } => body = past_fight(root, row, body, window, cx),
    }
    let preview = preview.and_then(|path| root.app.encounters.preview(path));
    let preview = preview
        .map(|preview| preparation(preview, &root.app.encounters.carry, joins, &scroll, cx).pr(XS));
    let preview = preview.map(|preview| {
        if !fold {
            return preview.into_any_element();
        }
        kit::Section::new("encounter-preparation", "Encounter preparation", false)
            .child(preview)
            .into_any_element()
    });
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

/// The state of the open fight, which leads back to it.
pub(super) fn open_state(
    row: &ListRow,
    part: &str,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let RowKind::Run { target, open, .. } = &row.kind else {
        return None;
    };
    let status = kit::Status::new(icons::RUN, open.clone()?, colors().muted);
    let id = name_id(format!("{part}-open:{}", target.path.display()));
    let link = kit::status_link(id, status).on_click(act(cx, ListAction::BackToRun));
    Some(link.into_any_element())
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
        kit::Link::object(name_id(format!("planned-{id}")), label.clone(), None)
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
        kit::Button::quiet("history-start", item.words.clone())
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
        body = body.child(
            line.child(kit::secondary_text(words))
                .child(edit(path, cx).flush()),
        );
    }
    let Some(active) = root.app.campaigns.active_campaign() else {
        return body;
    };
    let page = &mut root.app.encounters;
    let state = &mut root.pages.encounters.list.details;
    let read = match kept_read(page, &mut state.read, row, || {
        page.read_fight(target, true, &active)
    }) {
        Ok(read) => read,
        Err((tone, error)) => {
            return body.child(kit::Message::new(*tone, error.clone()).small());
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
    body = body.child(fight_rows("Final state", &read.rows, window));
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

/// The file of a fight is read again only when another row or another save is shown.
fn kept_read<'a>(
    page: &Encounters,
    kept: &'a mut Option<(Fight, FightDetails)>,
    row: &ListRow,
    read: impl FnOnce() -> FightDetails,
) -> &'a FightDetails {
    let key = (row.id.clone(), page.saved_runs_revision());
    let now = kept.take().filter(|(old, _)| *old == key);
    &kept.insert(now.unwrap_or_else(|| (key, read()))).1
}

/// How a fight in progress stands.
fn fight_now(
    root: &mut SplatRoot,
    row: &ListRow,
    target: &crate::encounter_run::RunTarget,
    window: &Window,
) -> Option<AnyElement> {
    let page = &root.app.encounters;
    if let Some(rows) = page.open_fight(target) {
        return Some(fight_rows("Now", &rows, window).into_any_element());
    }
    let active = root.app.campaigns.active_campaign()?;
    let kept = &mut root.pages.encounters.list.details.read;
    Some(
        match kept_read(page, kept, row, || page.read_fight(target, false, &active)) {
            Ok(read) => fight_rows("Now", &read.rows, window).into_any_element(),
            Err((tone, error)) => kit::Message::new(*tone, error.clone())
                .small()
                .into_any_element(),
        },
    )
}

fn fight_rows(heading: &'static str, rows: &[FightLine], window: &Window) -> Div {
    let c = colors();
    let names = rows.iter();
    let names = names.map(|row| kit::measure::width(window, Type::Body, &row.name));
    let names = names
        .fold(Pixels::ZERO, Pixels::max)
        .ceil()
        .min(PANEL_MIN_WIDTH * 0.45);
    let rows = rows.iter().map(|row| {
        let rest = row.rest.iter();
        let rest =
            rest.map(|(words, color)| kit::text(Type::Small, theme::color(*color), words.clone()));
        let rest = kit::fact::dotted_facts(rest);
        let temporary = row.temp.clone();
        let values = kit::flex_row()
            .flex_wrap()
            .items_baseline()
            .gap_x(M)
            .ty(Type::Small)
            .flex_1()
            .min_w_0()
            .child(kit::text(Type::Small, c.text, row.hp.clone()))
            .children(temporary.map(|words| kit::text(Type::Small, c.hp.temp, words)))
            .child(rest);
        let name = kit::body_text(row.name.clone());
        kit::flex_row()
            .items_baseline()
            .gap(M)
            .child(div().w(names).flex_none().child(name))
            .child(values)
    });
    kit::v_flex()
        .child(kit::group_heading(heading, 0, false))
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
        .pt(L)
        .gap(S)
        .child(kit::text::group_label("Fight rewards", 0))
        .child(copy);
    kit::v_flex()
        .child(heading)
        .child(kit::body_text(rewards.xp_words()))
        .children(loot)
        .child(kit::gap(S))
}

/// What the encounter or the group holds.
fn preparation(
    preview: &Preview,
    carry: &Carry,
    joins: &[Wave],
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> Div {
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
        const MAX: &str = " max";
        let hp = || side.iter().filter_map(|(_, member)| member.hp.words(carry));
        // The heading says it once where every row has a maximum only.
        let maximum = hp().next().is_some() && hp().all(|hp| hp.ends_with(MAX));
        let long = |hp: String| hp.contains('/') || hp.ends_with(MAX);
        let hp_width = match hp().any(long) {
            _ if maximum => XXL * 1.5,
            // `102/110 +12 temp` stays on one line.
            _ if hp().any(|hp| hp.contains('+')) => XXL * 4.0,
            true => XXL * 2.5,
            false => XXL,
        };
        let numbers = |member: &Participant| {
            let [cr, hp, ac] = numbers(member, carry);
            let hp = hp
                .strip_suffix(MAX)
                .filter(|_| maximum)
                .map(str::to_owned)
                .unwrap_or(hp);
            [cr, hp, ac]
        };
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
        let names = stats(
            Type::Label,
            ["CR", if maximum { "Max HP" } else { "HP" }, "AC"].map(str::to_owned),
        );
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
        .child(kit::focus::cut_past_ring(div()).child(sides));
    if !joins.is_empty() {
        body = body.child(kit::group_heading(
            "Groups that can join",
            joins.len(),
            false,
        ));
        body = body.children(joins.iter().map(|wave| {
            let after = wave.after.as_ref();
            let after = after.map(|after| format!(" · With it: {after}"));
            let detail = format!("{}{}", wave.detail, after.unwrap_or_default());
            let line = kit::v_flex().pb(XS).max_w(READER_MEASURE);
            line.child(kit::body_text(wave.name.clone()))
                .child(kit::secondary_text(detail))
        }));
    }
    body = with_notes(body, preview.file.clone(), preview.notes.clone(), scroll);
    if !preview.loot.is_empty() {
        body = body.child(kit::group_heading(
            "Encounter loot",
            preview.loot.len(),
            false,
        ));
        for line in &preview.loot {
            body = body.child(kit::h_flex().child(reward(line, cx)));
        }
    }
    body
}

fn with_notes(
    body: Div,
    file: crate::lookup::NoteFile,
    words: std::sync::Arc<str>,
    scroll: &gpui::ScrollHandle,
) -> Div {
    if words.is_empty() {
        return body;
    }
    let text = kit::Markdown::new("ledger-notes", words)
        .read_note()
        .document(file)
        .compact()
        .jump_in(scroll);
    body.child(kit::group_heading("Read-aloud and notes", 0, false))
        .child(text)
}

fn numbers(member: &Participant, carry: &Carry) -> [String; 3] {
    let ac = member.ac.map(|ac| ac.to_string());
    [member.cr.clone(), member.hp.words(carry), ac].map(|stat| stat.unwrap_or_else(|| "—".into()))
}
