//! The panel beside the list: a participant's card, Conditions and Correct, or the fight's Log,
//! Prep and arrivals. In a fight, the amount and the actions stay above it.
use super::{arrivals, correct, on_command, on_run, on_value};
use crate::encounter_run::{Command, Panel, Phase, RowFocus, Run, view};
use crate::gui::kit::WithTooltip;
use crate::gui::pages::party::sheet::{self as party_sheet, Reader, SpellHost, page_body};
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

/// The fight has one Prep and one Log, whatever card is selected.
pub(super) fn body_id(run: &Run, panel: Panel, index: usize) -> String {
    let owner = match panel {
        Panel::Log | Panel::Encounter | Panel::Groups => run.id().to_string(),
        _ => run.state().participants[index].key.clone(),
    };
    format!("run-panel-body-{panel:?}-{owner}")
}

/// The frame that every column on the right shares. `row` is the tabs that Ctrl+Tab steps.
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
    creatures: Option<arrivals::CreatureList>,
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
            top = top.child(action_status(run, actions, sheet, cx));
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
    if setup && panel != Panel::Groups {
        body = body.children(sync_block(run, cx));
    }
    if !fight && panel != Panel::Record && p.shows_death_saves() {
        body = body.child(death_saves(run, index, cx));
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
        Panel::Log => body.child(log(&root.pages.run, run, cx)),
        Panel::Encounter => body.child(prep(run, &scroll, cx)),
        Panel::Groups => {
            let room = inner - theme::SCROLL_BAR_WIDTH;
            body.children(arrivals::render(run, creatures, room, window, cx))
        }
    };
    let footer = match panel {
        Panel::Reference if !sheet && p.definition.path != MADE_UP => {
            super::footer::notes("run-reference-footer", run.snapshot_note(index), cx)
        }
        // A rest that D&D Beyond took, or changes that Stop sync dropped.
        Panel::Record => sync_editor::result(
            sync_editor::Host::Run(index),
            sync,
            &super::page_scope(),
            cx,
        ),
        Panel::Groups => super::footer::notes("run-arrivals-footer", run.arrival_note(), cx),
        _ => Vec::new(),
    };
    let row = if fight {
        "run-panel-fight-tabs"
    } else {
        "run-panel-tabs"
    };
    let body = kit::scroll::scroll_column_with(ElementId::Name(id.clone().into()), &scroll, body);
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

/// Before the fight the panel has its own title and tabs.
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
    let syncs = run.syncs().values();
    let conflicts = syncs
        .filter(|sync| sync.state() == SyncState::Conflict)
        .count();
    kit::v_flex()
        .child(line)
        .when(!fight, |top| {
            top.child(tabs(run, "run-panel-tabs", views, cx))
        })
        .child(kit::rule())
        .when(conflicts > 0 && run.state().phase == Phase::Setup, |top| {
            let label = crate::design::count(conflicts, "sync conflict", "sync conflicts");
            top.child(
                kit::Link::new("run-setup-conflicts", format!("Review {label}"))
                    .on_click(kit::clicked(cx, |root| super::review_conflict(root, None))),
            )
        })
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

fn death_saves(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let p = &run.state().participants[index];
    let (successes, failures) = (p.successes, p.failures);
    let name = p.name.clone();
    let button = |id, words: &'static str, name: &'static str| {
        kit::Button::quiet(id, words)
            .name(name)
            .density(Density::Read)
    };
    let words = view::death_save_words(successes, failures);
    let words = kit::text(Type::Small, colors().text, words);
    let buttons = kit::button::inline_line([
        button("run-death-success", "+ Success", "Add a death save success")
            .blocked((successes >= 3).then_some("Three successes are recorded."))
            .on_click(on_command(
                cx,
                Command::DeathSaves(index, successes + 1, failures),
            )),
        button("run-death-failure", "+ Failure", "Add a death save failure")
            .blocked((failures >= 3).then_some("Three failures are recorded."))
            .on_click(on_command(
                cx,
                Command::DeathSaves(index, successes, failures + 1),
            )),
        button("run-death-roll", "Roll", "Roll a death save")
            .icon(icons::DICE)
            .on_click(on_run(cx, move |run| {
                use splat::content::dice_text::{D20, RollLink};
                run.roll_link(Ask {
                    intent: rolls::Intent::Action,
                    link: RollLink::d20(D20::DeathSave, 0, ""),
                    occurrence: None,
                    mode: Mode::Normal,
                    roller: Some(index),
                    entry: rolls::RollSource::text(&name),
                    inspired: false,
                });
            })),
    ]);
    let line = kit::wrapping_row()
        .gap(theme::XS)
        .min_h(Density::Read.control())
        .child(div().w(px(150.0)).flex_none().child(words))
        .child(buttons);
    kit::v_flex()
        .child(kit::group_heading("Death saves", 0, true))
        .child(line)
        .child(kit::help(
            "Roll records the die only. Mark the result yourself. Use Correct to change a count.",
        ))
}

/// Each character whose sync has not settled, the selected one and the conflicts first.
pub(super) fn sync_block(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let name = |index: usize| Some(run.state().participants.get(index)?.shown_name());
    let ended = run.ended();
    let mut open: Vec<_> = run
        .syncs()
        .iter()
        .filter(|(_, sync)| sync.blocks_close())
        .filter_map(|(index, sync)| Some((*index, sync, name(*index)?)))
        .collect();
    open.sort_by_key(|(index, sync, _)| {
        let conflict = sync.state() == SyncState::Conflict;
        (!ended && *index != run.page.selected, !ended && !conflict)
    });
    let failed: Vec<_> = run
        .syncs()
        .iter()
        .filter(|(_, sync)| ended && sync.failed_action())
        .filter_map(|(index, sync)| Some((*index, sync, name(*index)?)))
        .collect();
    if open.is_empty() && failed.is_empty() {
        return None;
    }
    let mut block =
        kit::v_flex()
            .gap(theme::XS)
            .child(kit::group_heading("D&D Beyond sync", 0, false));
    if !open.is_empty() {
        let conflict = |(_, sync, _): &(usize, &splat_party::combat_sync::CombatSync, String)| {
            sync.state() == SyncState::Conflict
        };
        let help = if open.iter().any(conflict) {
            "Splat and D&D Beyond differ. Choose which values to keep."
        } else {
            "D&D Beyond has not confirmed these requests."
        };
        let stop = super::footer::sync_party(run, cx).filter(|_| ended);
        block = block.children(stop).child(kit::secondary_text(help));
    }
    for (index, sync, name) in open {
        block = block.child(kit::gap(theme::S));
        let state = sync.state();
        if state == SyncState::Conflict {
            let host = sync_editor::Host::Run(index);
            block = block.child(sync_editor::conflicts(host, sync, &name, false, cx));
            continue;
        }
        let mut status = super::roster::sync_status(state);
        status.word = format!("{name} · {}", status.word).into();
        block = block.child(kit::status(&status));
        if state == SyncState::Pending {
            block = block.child(kit::help(view::pending_words(sync)));
        }
    }
    for (index, sync, name) in failed {
        let host = sync_editor::Host::Run(index);
        let result = sync_editor::result(host, Some(sync), &super::page_scope(), cx);
        block = block
            .child(kit::gap(theme::S))
            .child(kit::text(Type::Strong, colors().text, name))
            .children(result);
    }
    Some(block.child(kit::rule()).into_any_element())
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
        let known =
            |value: Option<i64>| value.map_or_else(|| "Unknown".to_owned(), |n| n.to_string());
        let hp = splat_party::combat_sync::fraction(known(p.hp()), known(p.max_hp));
        let vital = |(label, value): (&'static str, String)| {
            kit::v_flex()
                .child(kit::text(Type::Label, c.text, label))
                .child(kit::text(Type::Stat, c.text, value))
        };
        let vitals = [
            ("ARMOR CLASS", known(p.armor_class)),
            ("HIT POINTS", hp),
            ("INITIATIVE", known(p.initiative)),
        ];
        let words = "Made up in this fight. It has no stat block.";
        return column
            .child(kit::text(Type::Body, c.muted, words))
            .child(
                kit::flex_row()
                    .gap(theme::XL)
                    .py(theme::S)
                    .children(vitals.map(vital)),
            )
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

/// The Party page's sheet for a linked character. Its numbers roll for this row.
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
    let sync = run.syncs().get(&index);
    let known = |words| kit::Status::new(freshness.icon, words, theme::color(freshness.color));
    let status = match sync {
        Some(sync)
            if matches!(
                sync.state(),
                SyncState::Error | SyncState::Conflict | SyncState::ReadOnly
            ) =>
        {
            super::roster::sync_status(sync.state())
        }
        Some(sync) if sync.ready() => known("Combat sync"),
        _ if run.connected => known("Connected"),
        _ => known("Not connected"),
    };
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

    // A sheet with no spells has no Spells page.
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
    let reader = Reader {
        key: "run",
        entries: party_sheet::entries(root, record, page),
        search: String::new(),
        roller: Some(index),
        actions: (page == 1).then(|| {
            let spells = party_sheet::entries(root, record, 2);
            tile_list(run, index, &spells)
        }),
    };
    let last = if page == 2 {
        SpellHost::Run
            .field(root, record, false, cx)
            .into_any_element()
    } else {
        kit::rule().into_any_element()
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
        .child(last)
        .child(page_body(root, record, page, Some(&live), reader, cx))
        .into_any_element()
}

/// A linked sheet's actions as tiles. A press arms an attack, a save or damage, or rolls a check.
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
        let (detail, facts) = rolls::tile_words(&chip);
        let marked = armed.as_ref().is_some_and(|view| view.marks(&chip));
        let id = ElementId::Name(format!("run-tile-{}", chip_key(run, index, at, &chip)).into());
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

/// A reload can move the shortcuts. The keyboard never follows a slot to another spell.
fn chip_key(run: &Run, row: usize, at: usize, chip: &rolls::Chip) -> String {
    let owner = &run.state().participants[row].key;
    let label = &chip.label;
    match chip.spell_occurrence {
        Some(spell) => {
            let (paragraph, line, item) = (spell.paragraph, spell.line, spell.item);
            format!("{owner}-{paragraph}-{line}-{item}-{label}")
        }
        None => format!("{owner}-{at}-{label}"),
    }
}

fn chip_ask(chip: &rolls::Chip, row: usize, entry: &str) -> Ask {
    let source = rolls::RollSource::text(entry);
    Ask {
        roller: Some(row),
        ..Ask::action(None, &source, chip.link.clone(), chip.spell_occurrence)
    }
}

/// The armed action or the last roll, in a place that keeps its height while the DM picks targets.
fn action_status(
    run: &Run,
    actions: bool,
    sheet: bool,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let actor = run.panel_row();
    let mut feedback = super::dock::amount_feedback(run, Panel::Reference, cx);
    let armed = run.armed_view();
    let slot = kit::v_flex().when(armed.is_some() || actions, |column| {
        column.min_h(Type::Small.line_px() * 3.0 + theme::XS + Density::Read.control())
    });
    if let Some(armed) = armed {
        let hint = if run.amount_refusal().is_some() {
            kit::v_flex()
                .min_h(Type::Small.line_px() * 2.0)
                .children(feedback.take())
        } else {
            kit::roll_link::armed_hint(&armed).pl(theme::S)
        };
        let actor = (actor != run.page.selected).then(|| {
            let kind = if sheet { "sheet" } else { "stat block" };
            let label = format!("{} · {kind}", run.state().participants[actor].shown_name());
            let words = kit::text::one_line(Type::Small, c.accent, label.clone());
            kit::target(super::cut("run-actor", words, label.clone()), label)
        });
        return slot
            .child(hint.pb(theme::XS))
            .child(
                kit::h_flex()
                    .flex_wrap()
                    .gap(theme::S)
                    .pl(theme::S)
                    .child(armed_controls(&armed, cx))
                    .children(feedback),
            )
            .children(actor);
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
            "Choose an action, then click its target.",
        ))
        .child(kit::secondary_text(
            "Click an underlined number to roll it separately.",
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

/// The actions as one line while Lookup or Notes hide the panel.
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
        let id = chip_key(run, row, at, chip);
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

/// The column of a wide window: Log or Prep when the DM opens it, else the newest log lines.
pub(super) fn reading_column(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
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
    let body = match panel {
        Panel::Log => log(&root.pages.run, run, cx),
        Panel::Encounter => prep(run, &scroll, cx),
        _ => {
            let rows = window.viewport_size().height / Type::Small.line_px() + 1.0;
            log_lines(run, rows as usize)
        }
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
}

/// The Log, newest first. `Copy log` copies it oldest first.
pub(super) fn log(page: &super::State, run: &Run, cx: &mut Context<SplatRoot>) -> AnyElement {
    let copy = page
        .copy_button(run, super::CopyOf::Log, cx)
        .hint("Copy the whole Log as text, oldest first.");
    kit::v_flex()
        .gap(px(2.0))
        .when(!run.state().log.is_empty(), |column| {
            column.child(kit::button::inset_toolbar(copy))
        })
        .child(log_lines(run, usize::MAX))
        .into_any_element()
}

fn log_lines(run: &Run, count: usize) -> AnyElement {
    let lines = &run.state().log;
    if lines.is_empty() {
        return kit::empty_state(
            icons::SESSIONS,
            "No log entries yet",
            "Start round 1 or open Correct to add a note.",
            None::<AnyElement>,
        )
        .into_any_element();
    }
    let lines = lines.iter().rev().take(count);
    kit::v_flex()
        .gap(px(2.0))
        .children(lines.map(|line| kit::text(Type::Small, colors().text, line.clone())))
        .into_any_element()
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
            root.ctx.set(crate::requests::EDIT_RUN_ENCOUNTER, source);
            if let Some(run) = root.app.encounters.run_mut() {
                run.prep_refusal = None;
            }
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
