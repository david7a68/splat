//! The panel beside the list: a participant's card, Conditions and Correct, or the fight's Log,
//! Prep and arrivals. In a fight, the amount and the actions stay above it.
use super::{arrivals, correct, on_run, on_value};
use crate::encounter_run::{Panel, Phase, RowFocus, Run, view};
use crate::gui::kit::WithTooltip;
use crate::gui::pages::party::sheet::{self as party_sheet, RunRow, page_body};
use crate::gui::pages::party::sync_editor;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::rolls::{self, Ask, Mode};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use theme::{Density, Type, TypeFace, colors};

pub(super) const MADE_UP: &str = "Made up in this fight";

pub(super) fn body_id(run: &Run, panel: Panel, index: usize) -> String {
    let owner = match panel {
        Panel::Log | Panel::Encounter | Panel::Groups => run.id().to_string(),
        _ => run.state().participants[index].key.clone(),
    };
    format!("run-panel-body-{panel:?}-{owner}")
}

pub(super) fn frame(row: &'static str, width: Pixels) -> gpui::Div {
    kit::tabs::scope(kit::v_flex(), row)
        .h_full()
        .w(width)
        .flex_none()
        .pl(theme::L)
        .border_l(theme::HAIRLINE_WIDTH)
        .border_color(colors().hairline)
}

pub(super) fn render(
    root: &SplatRoot,
    run: &Run,
    panel: Panel,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let live = super::is_running(run);
    let setup = run.state().phase == Phase::Setup;
    let fight = matches!(panel, Panel::Log | Panel::Encounter | Panel::Groups);
    let index = match panel {
        Panel::Reference => run.panel_row(),
        Panel::Conditions => run.key_row(),
        Panel::Record => run.page.record.unwrap_or(run.page.selected),
        _ => run.page.selected,
    };
    let Some(p) = run.state().participants.get(index) else {
        return div().into_any_element();
    };
    let inner = width - theme::L - theme::HAIRLINE_WIDTH;
    let id = body_id(run, panel, index);
    let scroll = root.pages.run.panel_scroll(&id);
    let sync = run.syncs().get(&index);
    let sheet = run.sheet_for == Some(index) && run.sheet.is_some();

    let mut top = kit::v_flex().flex_none();
    if live {
        if panel != Panel::Groups {
            top = top
                .child(super::dock::render(run, panel, inner, cx))
                .child(kit::rule());
        }
        if panel == Panel::Reference {
            let chips = || !run.chips(index).is_empty();
            let actions;
            if sheet {
                actions = run.page.sheet_page == 1 && chips();
            } else {
                let mut reading = root.pages.run.card.borrow_mut();
                reading.select(run.id(), &p.key, run.revision().revision());
                let links = run.content.as_deref();
                let links = links.map(crate::library::view::Links::revision);
                actions = reading.has_actions(links, chips);
                top = top.children(reading.shortcuts(&scroll, |name| {
                    kit::Button::quiet(ElementId::Name(format!("run-jump-{name}").into()), name)
                }));
            }
            top = top.child(action_status(run, actions, cx));
        }
        let other = index != run.page.selected;
        top = match panel {
            Panel::Record if other => {
                top.child(heading(panel, format!("Correct {}", p.shown_name()), cx))
            }
            Panel::Conditions if other => {
                let words = format!("Conditions for {}", p.shown_name());
                top.child(kit::text(Type::Heading, colors().text, words))
            }
            Panel::Reference | Panel::Conditions => top,
            _ => top.child(heading(panel, fight_title(panel).to_owned(), cx)),
        };
    } else {
        top = top.child(setup_top(run, panel, index, inner, window, cx));
    }

    let mut body = kit::v_flex().w_full().gap(theme::XS);
    if setup && !matches!(panel, Panel::Groups | Panel::Log) {
        body = body.children(sync_block(run, cx));
    }
    if !fight && panel != Panel::Record && p.shows_death_saves() {
        body = body.child(correct::death_saves(run, index, cx));
    }
    if live
        && !fight
        && let Some(sync) = sync.filter(|sync| sync.state() == SyncState::Conflict)
    {
        let host = sync_editor::Host::Run(index);
        body = body.child(sync_editor::conflicts(
            host,
            sync,
            &p.shown_name(),
            true,
            cx,
        ));
    }
    body = match panel {
        Panel::Reference => body.child(reference(root, run, index, sheet, &scroll, cx)),
        Panel::Conditions => {
            if run.page.wants_row(&p.key, RowFocus::Conditions)
                && let Some(handle) = root.pages.run.conditions_focus.first()
            {
                window.focus(handle, cx);
            }
            let width = inner - theme::SCROLL_BAR_WIDTH;
            let focus = &root.pages.run.conditions_focus;
            body.child(correct::conditions(run, index, width, focus, cx))
        }
        Panel::Record => {
            let wanted = run.page.wants_row(&p.key, RowFocus::Changes);
            let align = wanted.then_some(kit::reveal::Align::Top);
            let changes = super::stat_block::changes(p, false);
            body.children(changes.map(|block| kit::reveal::revealed(block, align)))
                .child(correct::render(run, index, window, cx))
        }
        Panel::Log => body,
        Panel::Encounter => body.child(prep(run, &scroll, cx)),
        Panel::Groups => {
            let room = inner - theme::SCROLL_BAR_WIDTH;
            body.children(arrivals::render(run, room, window, cx))
        }
    };
    let footer = match panel {
        Panel::Reference if !sheet && p.definition.path != MADE_UP => {
            super::footer::notes("run-reference-footer", run.snapshot_note(index), cx)
        }
        Panel::Record => sync_editor::result(
            sync_editor::Host::Run(index),
            sync,
            &super::page_scope(),
            cx,
        ),
        Panel::Groups => super::added(root, "run-arrivals-footer", "run", &super::page_scope(), cx),
        _ => Vec::new(),
    };
    let row = if fight {
        "run-panel-fight-tabs"
    } else {
        "run-panel-tabs"
    };
    let body = if panel == Panel::Log {
        log(&root.pages.run, run, cx)
    } else {
        let id = ElementId::Name(id.clone().into());
        kit::scroll::scroll_column_with(id, &scroll, body).into_any_element()
    };
    frame(row, width)
        .child(top)
        .child(div().flex_1().min_h_0().pt(theme::S).child(body))
        .children(kit::panes::message_footer(
            ElementId::Name(id.into()),
            footer,
        ))
        .when(live && panel != Panel::Groups, |panel| {
            panel.child(super::dock::dice(run, cx))
        })
        .into_any_element()
}

fn setup_top(
    run: &Run,
    panel: Panel,
    index: usize,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let c = colors();
    let p = &run.state().participants[index];
    let fight = matches!(panel, Panel::Log | Panel::Encounter | Panel::Groups);
    let (title, color) = if fight {
        (fight_title(panel).to_owned(), c.text)
    } else {
        (p.shown_name(), c.accent)
    };
    let shown = super::measure::fit_name(window, Type::Title, &title, room);
    let words = kit::text::one_line(Type::Title, color, shown);
    let line = kit::h_flex()
        .gap(theme::S)
        .child(super::cut("run-panel-title", words, title.clone()).flex_1())
        .when(fight, |line| line.child(close(&title, cx)));
    let card = if crate::encounter_run::is_player(p) {
        "Sheet"
    } else {
        "Stat block"
    };
    let views = [
        (Panel::Reference, card),
        (Panel::Conditions, "Conditions"),
        (Panel::Record, "Correct"),
    ];
    kit::v_flex()
        .child(line)
        .when(!fight, |top| {
            top.child(tabs(run, "run-panel-tabs", views, cx))
        })
        .child(kit::rule())
}

pub(super) fn fight_title(panel: Panel) -> &'static str {
    match panel {
        Panel::Log => "Log",
        Panel::Encounter => "Prep",
        Panel::Groups => "Add to fight",
        Panel::Record => "Correct",
        _ => "This fight",
    }
}

fn close(title: &str, cx: &mut Context<SplatRoot>) -> kit::IconButton {
    kit::IconButton::new(
        "run-back-to-creature",
        icons::CLOSE,
        format!("Close {title}"),
    )
    .on_click(on_run(cx, |run| match run.page.panel {
        Panel::Groups => run.close_arrivals(),
        panel => {
            if panel == Panel::Record {
                run.follow_with_keyboard();
            }
            run.page.show(Panel::Reference);
        }
    }))
}

pub(super) fn heading(panel: Panel, title: String, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let words = kit::text::one_line(Type::Heading, colors().text, title);
    kit::h_flex()
        .gap(theme::S)
        .child(words.flex_1().min_w_0())
        .child(close(fight_title(panel), cx))
}

pub(super) fn fight_tabs(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let views = [(Panel::Log, "Log"), (Panel::Encounter, "Prep")];
    tabs(run, "run-panel-fight-tabs", views, cx)
}

fn tabs<const N: usize>(
    run: &Run,
    id: &'static str,
    views: [(Panel, &'static str); N],
    cx: &mut Context<SplatRoot>,
) -> kit::Segmented {
    let page = &run.page;
    let reading = page.reading_column && matches!(page.panel, Panel::Log | Panel::Encounter);
    let shown = |panel| panel == page.panel || (reading && panel == Panel::Reference);
    let chosen = views
        .iter()
        .position(|(panel, _)| !page.hide_panel && shown(*panel));
    kit::Segmented::new(
        id,
        views.map(|(_, words)| words),
        chosen.unwrap_or(usize::MAX),
    )
    .on_select(on_value(cx, move |run, at: &usize| {
        run.page.show(views[*at].0);
        run.page.make_room();
    }))
}

pub(super) fn sync_block(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let ended = run.ended();
    let syncs = run.syncs().iter();
    let mut open: Vec<_> = syncs
        .filter(|(_, sync)| sync.blocks_close() || (ended && sync.failed_action()))
        .collect();
    open.sort_by_key(|(index, sync)| {
        let conflict = sync.state() == SyncState::Conflict;
        (**index != run.page.selected, !conflict)
    });
    let waits = open.iter().any(|(_, sync)| sync.blocks_close());
    let stop = super::footer::sync_party(run, cx).filter(|_| ended && waits);
    let mut block = kit::v_flex()
        .gap(theme::XS)
        .child(kit::group_heading("D&D Beyond sync", 0, false))
        .children(stop);
    for &(&index, sync) in &open {
        let name = run.state().participants.get(index)?.shown_name();
        let (host, state) = (sync_editor::Host::Run(index), sync.state());
        block = block.child(kit::gap(theme::S));
        if state == SyncState::Conflict {
            block = block.child(sync_editor::conflicts(host, sync, &name, false, cx));
            continue;
        }
        let mut status = super::roster::sync_status(state);
        status.word = format!("{name} · {}", status.word).into();
        let pending = (state == SyncState::Pending).then(|| kit::help(view::pending_words(sync)));
        block = block
            .child(kit::status(&status))
            .children(pending)
            .children(sync_editor::result(
                host,
                Some(sync),
                &super::page_scope(),
                cx,
            ));
    }
    (!open.is_empty()).then(|| block.child(kit::rule()).into_any_element())
}

fn reference(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    sheet: bool,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let column = kit::v_flex()
        .gap(theme::XS)
        .w_full()
        .children(super::ended::card_loot(run, index, cx));
    if p.definition.path == MADE_UP {
        let words = "Made up in this fight. It has no stat block.";
        return column
            .child(kit::text(Type::Body, c.muted, words))
            .into_any_element();
    }
    if let Some(record) = run.sheet.clone().filter(|_| sheet) {
        return column
            .child(linked_sheet(root, run, index, &record, cx))
            .into_any_element();
    }
    let card = root.pages.run.card.borrow();
    column
        .child(super::stat_block::render(run, index, scroll, &card, cx))
        .into_any_element()
}

fn linked_sheet(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    record: &splat::character::EntitySnapshot,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.state().participants[index];
    let live = splat_party::party::LiveValues {
        hp: p.hp(),
        max_hp: p.max_hp,
        temporary_hp: p.temporary_hp,
        conditions: p.conditions.clone(),
        death_saves: splat::character::DeathSaves {
            successes: u64::from(p.successes),
            failures: u64::from(p.failures),
        },
        death_saves_shown: p.shows_death_saves(),
    };
    let freshness = crate::party::freshness(record, run.connected);
    let known = || {
        let words = if run.connected {
            "Connected"
        } else {
            "Not connected"
        };
        kit::Status::new(freshness.icon, words, theme::color(freshness.color))
    };
    let state = run.row_sync_word(index);
    let status = state.map_or_else(known, super::roster::sync_status);
    let age = splat_party::party::record_age(record);
    let facts = kit::flex_row()
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .items_center()
        .child(kit::status(&status))
        .child(kit::secondary_text(format!(
            " · Last read {age} · HP from this fight"
        )));
    let art = run.row_art(&root.ctx, p);
    let name = &record.definition.splat_name;
    let art = art.map(|path| kit::portrait(Some(path.as_path()), name, theme::XXL));

    let spells = crate::party::has_spells(record);
    let pages = crate::party::SHEET_PAGES.iter().copied();
    let pages: Vec<(usize, &'static str)> =
        pages.filter(|(page, _)| *page != 2 || spells).collect();
    let numbers: Vec<usize> = pages.iter().map(|(page, _)| *page).collect();
    let words: Vec<_> = pages.iter().map(|(_, words)| *words).collect();
    let chosen = numbers.iter().position(|page| *page == run.page.sheet_page);
    let chosen = chosen.unwrap_or(0);
    let page = numbers[chosen];
    let tabs = kit::Segmented::new("run-sheet-pages", words, chosen)
        .small()
        .on_select(on_value(cx, move |run, at: &usize| {
            run.page.sheet_page = numbers[*at];
        }));
    let row = RunRow {
        index,
        live: &live,
        actions: (page == 1).then(|| {
            let spells = party_sheet::entries(root, record, 2);
            tile_list(run, index, &spells)
        }),
    };
    kit::tabs::scope(kit::v_flex(), "run-sheet-pages")
        .gap(theme::XS)
        .w_full()
        .children(super::stat_block::changes(p, false))
        .child(
            kit::flex_row()
                .items_start()
                .gap(theme::S)
                .children(art)
                .child(facts),
        )
        .child(tabs)
        .children((page != 2).then(kit::rule))
        .child(page_body(root, record, page, Some(row), cx))
        .into_any_element()
}

fn tile_list(
    run: &Run,
    index: usize,
    spells: &[splat_party::party::SheetEntry],
) -> (usize, AnyElement) {
    let c = colors();
    let chips = run.chips(index);
    let count = chips.len();
    let armed = run.armed_view().filter(|_| run.panel_row() == index);
    let name = run.state().participants[index].name.clone();
    let spell = |at: usize| {
        spells.iter().find_map(|entry| match &entry.body {
            splat_party::party::SheetBody::Spell(display) if entry.attack == Some(at) => {
                Some(display)
            }
            _ => None,
        })
    };
    let mut column = kit::v_flex().gap(theme::XS);
    for (at, chip) in chips.into_iter().enumerate() {
        let (detail, facts) = (rolls::tile_detail(&chip.link), rolls::tile_facts(&chip));
        let marked = armed.as_ref().is_some_and(|view| view.marks(&chip));
        let id = ElementId::Name(format!("run-tile-{}", chip_key(run, index, at)).into());
        let style = kit::action_tile::appearance(marked);
        let ask = chip_ask(&chip, index, &name);
        let icon = if marked {
            icons::ARMED
        } else {
            rolls::icon(&chip.link)
        };
        let label = rolls::link_label(&chip.link).to_owned();
        let words = kit::text::one_line(style.title, c.text, label.clone());
        let title = kit::h_flex()
            .gap(theme::XS)
            .child(kit::icon(icon, Type::Body, style.icon))
            .child(words.flex_1().min_w_0())
            .when(at < 9, |line| {
                line.child(kit::text(Type::Small, c.faint, format!("Ctrl+{}", at + 1)))
            });
        let tile = div()
            .id(id.clone())
            .role(gpui::Role::Button)
            .aria_label(chip.label.clone())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(theme::S)
            .map(|tile| style.frame(tile))
            .child(title)
            .child(kit::secondary_text(detail.clone()))
            .children(facts.map(kit::secondary_text))
            .on_click(kit::roll_link::press(ask.clone(), None));
        let inspired = run.can_buy_advantage(index);
        let tile = kit::roll_link::modes(tile.relative(), id.clone(), ask, None, inspired);
        let tile = kit::target(tile, chip.label.clone());
        column = if let Some(display) = spell(at) {
            let preview = kit::spell::Preview {
                action: kit::spell::Action::Target,
                roll: Some(detail),
                hint: rolls::with_mode_hint(&chip.link, String::new()),
            };
            column.child(kit::action_tile::Tile::spell(
                id,
                tile,
                label,
                display.clone(),
                preview,
            ))
        } else {
            let tile = tile.with_tooltip(rolls::with_mode_hint(&chip.link, chip.text));
            column.child(kit::focus::stop(tile, id, None, kit::focus::Ring::Edge))
        };
    }
    (count, column.into_any_element())
}

fn chip_key(run: &Run, row: usize, at: usize) -> String {
    format!("{}-{at}", run.state().participants[row].key)
}

fn chip_ask(chip: &rolls::Chip, row: usize, entry: &str) -> Ask {
    let source = rolls::RollSource::text(entry);
    Ask {
        roller: Some(row),
        ..Ask::action(None, &source, chip.link.clone(), chip.spell_occurrence)
    }
}

fn action_status(run: &Run, actions: bool, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let feedback = super::dock::amount_feedback(run, Panel::Reference, cx);
    let armed = run.armed_view();
    let slot = kit::v_flex().when(armed.is_some() || actions, |column| {
        column.min_h(Type::Small.line_px() * 3.0 + theme::XS + Density::Read.control())
    });
    if let Some(armed) = armed {
        let hint = kit::roll_link::armed_hint(&armed).pl(theme::S);
        return slot.child(hint.pb(theme::XS)).child(
            kit::h_flex()
                .flex_wrap()
                .gap(theme::S)
                .pl(theme::S)
                .child(armed_controls(&armed, cx))
                .children(feedback),
        );
    }
    let slot = slot.children(feedback);
    if let Some(roll) = run.card_roll() {
        let total = roll.total;
        let words = kit::text(Type::Strong, c.text, roll.headline())
            .id("run-card-roll")
            .flex_1()
            .min_w_0()
            .with_tooltip(roll.line());
        let mut line = kit::h_flex().gap(theme::S).child(words);
        if run.copyable_roll() == Some(total) {
            let button = kit::Button::secondary("run-transfer", format!("Apply {total} to…"))
                .density(Density::Read)
                .hint("Choose who gets this damage. Enter applies it.");
            let mut menu = kit::MenuButton::new("run-transfer-menu", button);
            for &index in &run.state().order {
                let p = &run.state().participants[index];
                let (key, name) = (p.key.clone(), p.shown_name());
                let item = kit::MenuItem::keyed(key.clone(), name.clone())
                    .accessible_name(format!("Put {total} in Amount for {name}"))
                    .on_click(on_run(cx, move |run| run.copy_roll(total, &key)));
                menu = menu.item(item);
            }
            line = line.child(menu);
        }
        return slot.child(line);
    }
    slot.when(actions, |slot| {
        slot.child(kit::secondary_text(
            "Choose an action, then click its target. Click an underlined number to roll only that.",
        ))
    })
}

fn armed_controls(view: &rolls::ArmedView, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::roll_link::armed_actions(
        view,
        |at| ElementId::Name(format!("run-armed-{at}").into()),
        |button, action| button.on_click(on_run(cx, move |run| run.armed_action(action))),
    )
    .flex_none()
}

pub(super) fn compact_actions(
    run: &Run,
    mut room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let row = run.panel_row();
    let actor = &run.state().participants[row];
    if let Some(armed) = run.armed_view() {
        let mode = match run.target_mode() {
            Some(Mode::Advantage) => " · Advantage",
            Some(Mode::Disadvantage) => " · Disadvantage",
            _ => "",
        };
        let action = rolls::link_label(&armed.link);
        let title = format!("{} · {action}{mode}", actor.shown_name());
        let words = kit::text::one_line(Type::Strong, colors().text, title.clone());
        let line = kit::h_flex()
            .gap(theme::S)
            .min_h(px(rolls::BAR_BUTTONS + 4.0))
            .child(super::cut("run-compact-armed", words, title).flex_1())
            .child(armed_controls(&armed, cx));
        return kit::v_flex()
            .flex_none()
            .child(line)
            .child(kit::secondary_text(armed.status))
            .into_any_element();
    }
    let chips = run.chips(row);
    let mut line = kit::h_flex()
        .relative()
        .child(kit::markdown::select::entry(
            ("run-compact", row),
            Some(crate::lookup::NoteFile::of(&actor.definition)),
        ))
        .gap(theme::XS)
        .h(px(rolls::BAR_BUTTONS + 4.0))
        .flex_none();
    if run.state().participants[run.page.selected].shows_death_saves() {
        let saves = kit::Button::quiet("run-compact-death-saves", "Death saves")
            .density(Density::Read)
            .on_click(on_run(cx, |run| run.page.wants_side_closed = true));
        room -= saves.leading_width(window) + theme::XS;
        line = line.child(kit::button::toolbar(saves));
    }
    let more = |count| {
        let words = format!("+{}", crate::design::count(count, "action", "actions"));
        kit::Button::secondary("run-compact-more", words)
            .hint("Show the other actions")
            .density(Density::Read)
    };
    room -= more(chips.len()).width(window);
    let mut menu = None;
    for (at, chip) in chips.iter().enumerate() {
        let id = chip_key(run, row, at);
        let ask = chip_ask(chip, row, &actor.name);
        let button = ElementId::Name(format!("run-compact-{id}").into());
        let button = kit::Button::secondary(button, chip.label.clone())
            .icon(rolls::icon(&chip.link))
            .density(Density::Read)
            .hint(rolls::with_mode_hint(&chip.link, chip.text.clone()));
        room -= button.width(window) + theme::XS;
        if room >= px(0.0) {
            let inspired = run.can_buy_advantage(row);
            line = line.child(kit::roll_link::button(button, ask, inspired));
            continue;
        }
        let mut item =
            kit::MenuItem::keyed(id, chip.label.clone()).on_click(kit::roll_link::press(ask, None));
        if at < 9 {
            item = item.key(format!("Ctrl+{}", at + 1));
        }
        let rest = menu.take().unwrap_or_else(|| {
            kit::MenuButton::new(("run-compact-menu", row), more(chips.len() - at))
        });
        menu = Some(rest.item(item));
    }
    line.children(menu)
        .child(kit::markdown::select::end())
        .into_any_element()
}

pub(super) fn reading_column(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let panel = run.page.panel;
    let own = matches!(panel, Panel::Log | Panel::Encounter);
    let (id, top) = if own {
        let top = heading(panel, fight_title(panel).to_owned(), cx);
        (body_id(run, panel, run.page.selected), top)
    } else {
        let words = kit::text(Type::Heading, colors().text, "Recent log");
        let top = kit::h_flex().min_h(Density::Read.control()).child(words);
        (format!("run-recent-log-{}", run.id()), top)
    };
    let scroll = root.pages.run.panel_scroll(&id);
    if panel == Panel::Log {
        let column = kit::v_flex().size_full().child(top.pb(theme::S)).child(
            div()
                .flex_1()
                .min_h_0()
                .child(log(&root.pages.run, run, cx)),
        );
        let column = frame("run-panel-fight-tabs", width).child(column);
        return kit::target(column, "Run reading column").into_any_element();
    }
    let body = if panel == Panel::Encounter {
        prep(run, &scroll, cx)
    } else {
        let rows = window.viewport_size().height / Type::Small.line_px() + 1.0;
        let lines = run.state().log.iter().rev().take(rows as usize);
        kit::v_flex()
            .gap(px(2.0))
            .children(lines.map(|line| log_line(line)))
            .into_any_element()
    };
    let pane = kit::Pane::new(ElementId::Name(id.into()))
        .flush()
        .scroll(&scroll)
        .header(top.pb(theme::S))
        .child(body);
    kit::target(
        frame("run-panel-fight-tabs", width).child(pane),
        "Run reading column",
    )
    .into_any_element()
}

/// The Log, newest first, with only its rows in view built.
pub(super) fn log(page: &super::State, run: &Run, cx: &mut Context<SplatRoot>) -> AnyElement {
    if run.state().log.is_empty() {
        return kit::empty_state(
            icons::SESSIONS,
            "No log entries yet",
            "Start round 1 or open Correct to add a note.",
            None::<AnyElement>,
        )
        .into_any_element();
    }
    let rows = kit::virtual_list::visible_rows(cx, |root: &mut SplatRoot, at, _, cx| {
        let run = root.app.encounters.run()?;
        if at > 0 {
            let line = run.state().log.iter().rev().nth(at - 1)?;
            return Some(log_line(line).pt(px(2.0)).into_any_element());
        }
        let copy = root.pages.run.copy_button(run, super::CopyOf::Log, cx);
        let copy = copy.hint("Copy the whole Log as text, oldest first.");
        let sync = (!super::is_running(run)).then(|| sync_block(run, cx));
        let top = kit::v_flex().children(sync.flatten());
        Some(
            top.child(kit::button::inset_toolbar(copy))
                .into_any_element(),
        )
    });
    let id = ElementId::Name(body_id(run, Panel::Log, 0).into());
    let list = page.log_list(run);
    kit::measured_column(id, &list, move |at, window, cx| {
        let row = rows(at..at + 1, window, cx).pop();
        row.unwrap_or_else(|| div().into_any_element())
    })
    .into_any_element()
}

fn log_line(line: &str) -> gpui::Div {
    kit::text(Type::Small, colors().text, line.to_owned())
}

pub(super) fn prep(
    run: &Run,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (prep, technical) = run.prep();
    let source = run.source;
    let edit = kit::Button::quiet("run-edit-encounter", "Open in Encounters")
        .hint("Edit the encounter. Press Alt+Left to return to the fight.")
        .on_click(kit::clicked(cx, move |root| {
            root.app.edit_run_encounter(source);
        }));
    let refusal = run.prep_refusal.as_ref();
    let edit = kit::v_flex()
        .when(!prep.is_empty(), |column| column.pl(theme::S))
        .items_start()
        .child(kit::button::line([edit]))
        .children(refusal.map(|refusal| kit::secondary_text(refusal.reason().to_owned())));
    let words = |id: &'static str, words: &str| {
        kit::markdown::Markdown::new(id, words.to_owned())
            .entry("Prep")
            .compact()
            .jump_in(scroll)
    };
    let mut column = kit::v_flex().gap(theme::XS);
    column = if prep.is_empty() {
        column.child(kit::empty_state(
            icons::SESSIONS,
            "No prep notes yet",
            "Add read-aloud text or notes when you edit the encounter.",
            Some(edit),
        ))
    } else {
        column
            .child(edit)
            .child(kit::text::group_label(view::READ_ALOUD, 0))
            .child(words("run-prep", prep).read_note())
    };
    column
        .children(technical.map(|technical| {
            let words = words("run-prep-technical-body", technical);
            let section = kit::QuietSection::new("run-prep-technical", "Technical details");
            section.child(words).into_any_element()
        }))
        .into_any_element()
}
