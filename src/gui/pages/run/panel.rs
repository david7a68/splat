//! The selected card and the views that run beside the roster. Setup keeps
//! its tabs. Live play has pinned controls around a scrolling document.
use super::{on_command, on_run};
use crate::design::outcome::plain::PlainLine;
use crate::encounter_run::ad_hoc::ArrivalFocus;
use crate::encounter_run::{
    Command, FocusTarget, MAX_FROM_SHEET, Panel, Participant, Phase, RowFocus, Run, view,
};
use crate::gui::kit::WithTooltip;
use crate::gui::pages::party::sync_editor;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::rolls::{self, Ask, Mode};
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, Styled, Window, div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use std::rc::Rc;
use theme::{Density, Type, TypeExt, TypeFace, colors};
use uuid::Uuid;

/// The creature search's matches (`creature_list`): the list's keys, its rows, and how many
/// match in all.
pub(super) struct CreatureList {
    keys: kit::Keys<SplatRoot>,
    list: Option<AnyElement>,
    matches: usize,
    shown: usize,
}

/// The creature search's matches in the Groups panel, as a key list (`kit::Keys`): Up and Down
/// in the search move over them, Enter or a press picks the active one. None while the panel
/// shows something else or a creature is picked. A match has no row command, so a row opens no
/// menu. Only the rows in view are built, [`CREATURE_ROWS`] at most, and the list scrolls to the
/// active row; a row is known by its creature's entry (its source, file and id), so two
/// creatures that read the same are two rows.
pub(super) fn creature_list(
    root: &mut SplatRoot,
    cx: &mut Context<SplatRoot>,
) -> Option<CreatureList> {
    let run = root.app.encounters.run().filter(|run| {
        run.page.panel() == Panel::Groups && !run.page.hide_panel() && run.ad_hoc.picked.is_none()
    })?;
    let (matches, shown) = run.creature_matches();
    let count = matches.len();
    let (index, new) = root
        .pages
        .run
        .creature_index
        .made((matches.revision(), shown), || {
            matches
                .iter()
                .take(shown)
                .map(|creature| Some(SharedString::from(creature_key(creature))))
                .collect()
        });
    if new {
        root.pages.run.creature_keys.reset();
    }
    let picked = std::sync::Arc::clone(&matches);
    let keys = kit::Keys::new(
        shown,
        CREATURE_ROWS,
        |root: &mut SplatRoot| &mut root.pages.run.creature_keys,
        move |root: &mut SplatRoot, row, _, cx| {
            if let (Some(run), Some(creature)) = (root.app.encounters.run_mut(), picked.get(row)) {
                run.ad_hoc.picked = Some(creature.clone());
            }
            cx.notify();
        },
    )
    .indexed(move |_| Rc::clone(&index));
    let list = (shown > 0).then(|| {
        // The list makes each row one of its own: listed, its height, and a press that acts as
        // Enter does (`kit::Keys::list`). The row that matches the typed name is the chosen one.
        keys.list(
            "run-creature-keys",
            "Creatures",
            root,
            Density::Glance.row(),
            move |_: &mut SplatRoot, at, _, _| {
                let creature = matches.get(at)?;
                Some(kit::two_line_row(
                    ElementId::Name(format!("run-creature-{}", creature_key(creature)).into()),
                    creature.entry.name.clone(),
                    creature.detail.clone(),
                    at == 0 && matches.exact == 1,
                ))
            },
            cx,
        )
    });
    Some(CreatureList {
        keys,
        list,
        matches: count,
        shown,
    })
}

/// The most creature matches in view at once: more scroll.
const CREATURE_ROWS: usize = 8;

/// A fight has one Prep and one Log, regardless of which card is selected.
pub(super) fn body_id(run: &Run, panel: Panel, index: usize) -> String {
    let owner = match panel {
        Panel::Log | Panel::Encounter | Panel::Groups => run.id().to_string(),
        _ => run.state().participants[index].key.clone(),
    };
    format!("run-panel-body-{panel:?}-{owner}")
}

/// A creature match's identity in its list: its source, its file and its entry's id. Two
/// packages can hold one file of one id, so the source is part of it.
fn creature_key(creature: &crate::encounter_run::ad_hoc::RunCreature) -> String {
    format!(
        "{:?}|{}|{}",
        creature.source, creature.entry.path, creature.entry.id
    )
}

/// The panel, `width` wide, with its gutter and hairline on the left.
pub(super) fn render(
    root: &SplatRoot,
    run: &Run,
    panel: Panel,
    width: Pixels,
    arrival_lines: Vec<PlainLine<view::ArrivalPress>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let live = run.state().phase == Phase::Running;
    let fight = matches!(panel, Panel::Log | Panel::Encounter | Panel::Groups);
    let index = match panel {
        Panel::Reference => run.panel_row(),
        Panel::Conditions => run.key_row(),
        Panel::Record => run.page.record_row(),
        _ => run.page.selected(),
    };
    let Some(p) = run.state().participants.get(index) else {
        return div().into_any_element();
    };
    let title = if fight {
        fight_title(panel).to_owned()
    } else {
        p.shown_name()
    };
    let is_sheet = crate::encounter_run::is_player(p);
    // The panel's own room: its width less the gutter before its words.
    let inner = width - theme::L - theme::HAIRLINE_WIDTH;
    // A long name gives up whole words, keeping its copy number.
    let shown = super::measure::fit_name(window, Type::Title, &title, inner);
    let top = if live {
        let mut top = kit::v_flex().flex_none();
        if panel != Panel::Groups {
            top = top
                .child(super::dock::render(run, panel, inner, cx))
                .child(kit::rule());
        }
        let mut actions = false;
        if panel == Panel::Reference && !(run.sheet.is_some() && run.sheet_for == Some(index)) {
            let scroll = root.pages.run.panel_scroll(&body_id(run, panel, index));
            let mut reading = root.pages.run.card.borrow_mut();
            reading.select(run.id(), &p.key, run.revision().revision());
            actions = reading.has_actions(
                run.content
                    .as_deref()
                    .map(crate::library::view::Links::revision),
                || !run.chips(index).is_empty(),
            );
            top = top.children(reading.shortcuts(&scroll, |name| {
                kit::Button::quiet(ElementId::Name(format!("run-jump-{name}").into()), name)
            }));
        } else if panel == Panel::Reference && run.page.sheet_page() == 1 {
            actions = !run.chips(index).is_empty();
        }
        if panel == Panel::Reference {
            top = top.child(action_status(run, actions, cx));
        }
        if panel == Panel::Record && index != run.page.selected() {
            top = top.child(titled_heading(panel, format!("Correct {title}"), cx));
        } else if fight || panel == Panel::Record {
            top = top.child(heading(panel, cx));
        } else if panel == Panel::Conditions && index != run.page.selected() {
            top = top.child(kit::text(
                Type::Heading,
                c.text,
                format!("Conditions for {title}"),
            ));
        }
        top
    } else {
        kit::v_flex()
            .flex_none()
            .child(
                kit::h_flex()
                    .gap(theme::S)
                    .child(
                        div()
                            .id("run-panel-title")
                            .flex_1()
                            .min_w_0()
                            .ty(Type::Title)
                            .text_color(if fight { c.text } else { c.accent })
                            .truncate()
                            .child(shown)
                            .with_tooltip(title.clone()),
                    )
                    .when(fight, |line| line.child(close(&title, cx))),
            )
            .when(!fight, |top| {
                top.child(participant_tabs(
                    run,
                    if is_sheet { "Sheet" } else { "Stat block" },
                    cx,
                ))
            })
            .child(kit::rule())
    };
    let mut body = kit::v_flex().w_full().gap(theme::XS);
    let mut top = top;
    if run.state().phase == Phase::Setup {
        let conflicts = run
            .syncs()
            .values()
            .filter(|sync| sync.state() == SyncState::Conflict)
            .count();
        if conflicts > 0 {
            let label = crate::design::count(conflicts, "sync conflict", "sync conflicts");
            top = top.child(
                kit::Link::new("run-setup-conflicts", format!("Review {label}"))
                    .on_click(kit::clicked(cx, |root| super::review_conflict(root, None))),
            );
        }
        if panel != Panel::Groups {
            body = body.children(sync_block(run, cx));
        }
    }
    if !fight && panel != Panel::Record && p.shows_death_saves() {
        body = body.child(death_saves(run, index, cx));
    }
    if live
        && !fight
        && let Some(sync) = run.syncs().get(&index)
        && sync.state() == SyncState::Conflict
    {
        body = body.child(sync_editor::conflicts(
            sync_editor::Host::Run(index),
            sync,
            &p.shown_name(),
            true,
            cx,
        ));
    }
    // The stat block's notice is the panel's footer, so the stat block keeps its top.
    let stat_block = panel == Panel::Reference
        && !(run.sheet.is_some() && run.sheet_for == Some(index))
        && p.definition.path != "Made up in this fight";
    let footer = if stat_block {
        super::stat_block::footer(run, index, cx)
    } else if panel == Panel::Record && !fight {
        // This row's sync result (a rest D&D Beyond took, or one Stop sync dropped).
        crate::gui::pages::party::sync_editor::result(
            crate::gui::pages::party::sync_editor::Host::Run(index),
            run.syncs().get(&index),
            &super::page_scope(),
            cx,
        )
    } else {
        Vec::new()
    };
    body = match panel {
        Panel::Reference => body.child(reference(root, run, index, cx)),
        Panel::Conditions => {
            if run.page.wants_row(&p.key, RowFocus::Conditions)
                && let Some(handle) = root.pages.run.conditions_focus.first()
            {
                window.focus(handle, cx);
            }
            body.child(conditions(
                run,
                index,
                inner - theme::SCROLL_BAR_WIDTH,
                &root.pages.run.conditions_focus,
                cx,
            ))
        }
        Panel::Record => body
            .children(changes_block(p).map(|block| {
                kit::reveal::revealed(
                    block,
                    run.page
                        .wants_row(&p.key, RowFocus::Changes)
                        .then_some(kit::reveal::Align::Top),
                )
            }))
            .child(record(run, index, window, cx)),
        Panel::Log => body.child(log(&root.pages.run, run, cx)),
        Panel::Encounter => body.child(prep(
            run,
            &root.pages.run.panel_scroll(&body_id(run, panel, index)),
            cx,
        )),
        // Its own list, below (`arrivals_list`).
        Panel::Groups => body,
    };
    let footer = if panel == Panel::Groups {
        arrivals_footer(arrival_lines, cx)
    } else {
        footer
    };
    // Ctrl+Tab in the panel steps the row that holds its panel (`kit::tabs::scope`).
    let row = if [Panel::Reference, Panel::Conditions, Panel::Record].contains(&panel) {
        "run-panel-tabs"
    } else {
        "run-panel-fight-tabs"
    };
    kit::tabs::scope(kit::v_flex(), row)
        .h_full()
        .w(width)
        .flex_none()
        .pl(theme::L)
        .border_l(theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(top)
        .child(div().flex_1().min_h_0().pt(theme::S).child({
            if panel == Panel::Groups {
                arrivals_list(root, run, inner, cx)
            } else {
                let id = body_id(run, panel, index);
                let scroll = root.pages.run.panel_scroll(&id);
                kit::scroll::scroll_column_with(ElementId::Name(id.into()), &scroll, body)
                    .into_any_element()
            }
        }))
        .children(kit::panes::message_footer(
            ElementId::Name(body_id(run, panel, index).into()),
            footer,
        ))
        .when(live && panel != Panel::Groups, |panel| {
            panel.child(super::dock::dice(run, cx))
        })
        .into_any_element()
}

fn fight_title(panel: Panel) -> &'static str {
    match panel {
        Panel::Log => "Log",
        Panel::Encounter => "Prep",
        Panel::Groups => "Add to fight",
        Panel::Record => "Correct",
        _ => "This fight",
    }
}

/// The same close control in every phase, including the separate reading column.
fn close(title: &str, cx: &mut Context<SplatRoot>) -> kit::IconButton {
    kit::IconButton::new(
        "run-back-to-creature",
        icons::CLOSE,
        format!("Close {title}"),
    )
    .on_click(on_run(cx, |run| {
        if run.page.panel() == Panel::Groups {
            run.close_arrivals();
        } else {
            if run.page.panel() == Panel::Record {
                run.follow_with_keyboard();
            }
            run.page.show(Panel::Reference);
        }
    }))
}

pub(super) fn heading(panel: Panel, cx: &mut Context<SplatRoot>) -> gpui::Div {
    titled_heading(panel, fight_title(panel).to_owned(), cx)
}

fn titled_heading(panel: Panel, title: String, cx: &mut Context<SplatRoot>) -> gpui::Div {
    kit::h_flex()
        .gap(theme::S)
        .child(
            kit::text::one_line(Type::Heading, colors().text, title)
                .flex_1()
                .min_w_0(),
        )
        .child(close(fight_title(panel), cx))
}

pub(super) fn fight_tabs(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    tabs(
        run,
        "run-panel-fight-tabs",
        ["Log", "Prep"],
        [Panel::Log, Panel::Encounter],
        cx,
    )
}

fn participant_tabs(
    run: &Run,
    reference: &'static str,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    tabs(
        run,
        "run-panel-tabs",
        [reference, "Conditions", "Correct"],
        [Panel::Reference, Panel::Conditions, Panel::Record],
        cx,
    )
}

fn tabs<const N: usize>(
    run: &Run,
    id: &'static str,
    labels: [&'static str; N],
    panels: [Panel; N],
    cx: &mut Context<SplatRoot>,
) -> kit::Segmented {
    let chosen = panels
        .iter()
        .position(|panel| {
            !run.page.hide_panel()
                && (*panel == run.page.panel()
                    || (run.page.reading_column()
                        && *panel == Panel::Reference
                        && matches!(run.page.panel(), Panel::Log | Panel::Encounter)))
        })
        .unwrap_or(usize::MAX);
    kit::Segmented::new(id, labels, chosen).on_select(kit::on_edit(cx, move |root, at: &usize| {
        if let Some(run) = root.app.encounters.run_mut() {
            run.page.show(panels[*at]);
            run.page.make_room();
        }
    }))
}

/// The Arrivals footer: the newest arrival's result with a tie's `Move`, and each group's
/// reason its Add waits for (`groups_tab`'s footer, `Run::arrival_lines`). A press goes to
/// `Run::arrival_press` with its ticket: a Move whose step is no longer the newest does nothing.
fn arrivals_footer(
    lines: Vec<PlainLine<view::ArrivalPress>>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::messages::lines(
        "run-arrivals-footer",
        &super::page_scope(),
        lines,
        kit::messages::handler(cx, |root, press, _, cx| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.arrival_press(press);
            }
            cx.notify();
        }),
    )
}

/// Death saves: the counts, `+ Success`, `+ Failure` and a roll (`death_saves`).
fn death_saves(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let p = &run.state().participants[index];
    let (successes, failures) = (p.successes, p.failures);
    let name = p.name.clone();
    kit::v_flex()
        .child(kit::group_heading("Death saves", 0, true))
        .child(
            kit::wrapping_row()
                .gap(theme::XS)
                .min_h(Density::Read.control())
                .child(div().w(px(150.0)).flex_none().child(kit::text(
                    Type::Small,
                    c.text,
                    view::death_save_words(successes, failures),
                )))
                .child(kit::button::inline_line([
                    kit::Button::quiet("run-death-success", "+ Success")
                        .name("Add a death save success")
                        .density(Density::Read)
                        .blocked((successes >= 3).then_some("Three successes are recorded."))
                        .on_click(on_command(
                            cx,
                            Command::DeathSaves(index, successes + 1, failures),
                        )),
                    kit::Button::quiet("run-death-failure", "+ Failure")
                        .name("Add a death save failure")
                        .density(Density::Read)
                        .blocked((failures >= 3).then_some("Three failures are recorded."))
                        .on_click(on_command(
                            cx,
                            Command::DeathSaves(index, successes, failures + 1),
                        )),
                    kit::Button::quiet("run-death-roll", "Roll")
                        .icon(icons::DICE)
                        .name("Roll a death save")
                        .density(Density::Read)
                        .on_click(on_run(cx, move |run| {
                            run.roll_link(Ask {
                                intent: rolls::Intent::Action,
                                link: splat::content::dice_text::RollLink::d20(
                                    splat::content::dice_text::D20::DeathSave,
                                    0,
                                    "",
                                ),
                                occurrence: None,
                                mode: Mode::Normal,
                                roller: Some(index),
                                entry: rolls::RollSource::text(&name),
                                inspired: false,
                            });
                        })),
                ])),
        )
        .child(kit::help(
            "Roll records the die only. Mark the result yourself. Use Correct to change a count.",
        ))
}

/// `D&D Beyond sync` in setup: each character whose sync has not settled (`sync_block`).
pub(super) fn sync_block(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let mut names: Vec<(usize, String)> = run
        .syncs()
        .iter()
        .filter(|(_, sync)| sync.blocks_close())
        .filter_map(|(index, _)| Some((*index, run.state().participants.get(*index)?.shown_name())))
        .collect();
    // A review link reveals that participant first, even with pending requests above it.
    if run.state().phase == Phase::Setup {
        names.sort_by_key(|(index, _)| {
            (
                *index != run.page.selected(),
                run.syncs()[index].state() != SyncState::Conflict,
            )
        });
    }
    let failures = run
        .syncs()
        .iter()
        .filter(|(_, sync)| run.ended() && sync.failed_action())
        .filter_map(|(index, sync)| Some((*index, sync, run.state().participants.get(*index)?)))
        .collect::<Vec<_>>();
    if names.is_empty() && failures.is_empty() {
        return None;
    }
    let any_conflict = names.iter().any(|(index, _)| {
        run.syncs()
            .get(index)
            .is_some_and(|sync| sync.state() == SyncState::Conflict)
    });
    let mut block = kit::v_flex()
        .gap(theme::XS)
        .child(kit::group_heading("D&D Beyond sync", 0, false))
        .when(run.ended() && !names.is_empty(), |block| {
            block.children(super::footer::sync_party(run, cx))
        })
        .when(!names.is_empty(), |block| {
            block.child(kit::secondary_text(if any_conflict {
                "Splat and D&D Beyond differ. Choose which values to keep."
            } else {
                "D&D Beyond has not confirmed these requests."
            }))
        });
    for (index, name) in names {
        let Some(sync) = run.syncs().get(&index) else {
            continue;
        };
        block = block.child(kit::gap(theme::S));
        if sync.state() == SyncState::Conflict {
            block = block.child(sync_editor::conflicts(
                sync_editor::Host::Run(index),
                sync,
                &name,
                false,
                cx,
            ));
        } else {
            let status = super::roster::sync_status(sync.state());
            block = block.child(kit::status(&kit::Status::new(
                status.icon.clone(),
                format!("{name} · {}", status.word),
                status.color,
            )));
            if sync.state() == SyncState::Pending {
                block = block.child(kit::help(view::pending_words(sync)));
            }
        }
    }
    for (index, sync, participant) in failures {
        block = block
            .child(kit::gap(theme::S))
            .child(kit::text(
                Type::Strong,
                colors().text,
                participant.shown_name(),
            ))
            .children(crate::gui::pages::party::sync_editor::result(
                crate::gui::pages::party::sync_editor::Host::Run(index),
                Some(sync),
                &super::page_scope(),
                cx,
            ));
    }
    Some(block.child(kit::rule()).into_any_element())
}

/// What the encounter or group changed on this creature (`changes_block`).
fn changes_block(p: &Participant) -> Option<AnyElement> {
    super::stat_block::changes(p, false)
}

/// AC, HP and initiative in columns (`vital_columns`).
fn vitals(columns: &[(&'static str, String)]) -> impl IntoElement {
    let c = colors();
    kit::flex_row()
        .gap(theme::XL)
        .py(theme::S)
        .children(columns.iter().map(|(label, value)| {
            kit::v_flex()
                .child(kit::text(Type::Label, c.text, *label))
                .child(kit::text(Type::Stat, c.text, value.clone()))
        }))
}

/// The stat block or sheet tab (`reference_tab`): the loot on the card, the starting snapshot's
/// notice, the values, the action tiles and the rules text.
fn reference(root: &SplatRoot, run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let definition = &p.definition;
    let mut column = kit::v_flex().gap(theme::XS).w_full();
    column = column.children(super::ended::card_loot(run, index, cx));
    if definition.path == "Made up in this fight" {
        let unknown =
            |value: Option<i64>| value.map_or_else(|| "Unknown".to_owned(), |n| n.to_string());
        return column
            .child(kit::text(
                Type::Body,
                c.muted,
                "Made up in this fight. It has no stat block.",
            ))
            .child(vitals(&[
                ("ARMOR CLASS", unknown(p.armor_class)),
                (
                    "HIT POINTS",
                    splat_party::combat_sync::fraction(unknown(p.hp()), unknown(p.max_hp)),
                ),
                ("INITIATIVE", unknown(p.initiative)),
            ]))
            .into_any_element();
    }
    // A linked character shows the same sheet as the Party page, with its age.
    if let Some(record) = run.sheet.clone().filter(|_| run.sheet_for == Some(index)) {
        return column
            .child(sheet(root, run, index, &record, cx))
            .into_any_element();
    }
    let scroll = root
        .pages
        .run
        .panel_scroll(&body_id(run, Panel::Reference, index));
    super::stat_block::render(run, index, &scroll, &root.pages.run.card.borrow(), cx)
}

/// A linked character's Sheet tab (`reference_tab`): what the run changed, the sheet's age and
/// where its values come from beside its portrait, then the Party page's sheet pages
/// (`party::sheet::page_body`), whose numbers roll for this row and whose attacks are the run's
/// own tiles.
fn sheet(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    record: &splat::character::EntitySnapshot,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use crate::gui::pages::party::sheet::{Reader, page_body};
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
    // The sheet's page tabs head the sheet, inside the panel's own scope (`kit::tabs::scope`).
    let mut column = kit::tabs::scope(kit::v_flex(), "run-sheet-pages")
        .gap(theme::XS)
        .w_full();
    // The death saves are above, below the tabs; the status follows.
    if p.shows_death_saves() {
        column = column.child(kit::gap(theme::L));
    }
    column = column.children(changes_block(p));
    let freshness = crate::party::freshness(record, run.connected);
    let sync = run.syncs().get(&index);
    let age = splat_party::party::record_age(record);
    let facts = format!(" · Last read {age} · HP from this fight");
    let status = match sync.map(|s| s.state()) {
        Some(state @ (SyncState::Error | SyncState::Conflict | SyncState::ReadOnly)) => {
            super::roster::sync_status(state)
        }
        _ if sync.is_some_and(|s| s.ready()) => {
            kit::Status::new(freshness.icon, "Combat sync", theme::color(freshness.color))
        }
        _ => kit::Status::new(
            freshness.icon,
            if run.connected {
                "Connected"
            } else {
                "Not connected"
            },
            theme::color(freshness.color),
        ),
    };
    let art = run.row_art(&root.ctx, p);
    column = column.child(
        kit::flex_row()
            .items_start()
            .gap(theme::S)
            .children(art.map(|path| {
                kit::portrait(
                    Some(path.as_path()),
                    &record.definition.splat_name,
                    theme::XXL,
                )
            }))
            .child(
                kit::flex_row()
                    .flex_wrap()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .child(kit::status(&status))
                    .child(kit::secondary_text(facts)),
            ),
    );
    // A sheet with no spells has no Spells page.
    let spells = crate::party::has_spells(record);
    let pages: Vec<(usize, &'static str)> = crate::party::SHEET_PAGES
        .iter()
        .copied()
        .filter(|(page, _)| *page != 2 || spells)
        .collect();
    let page = if !spells && run.page.sheet_page() == 2 {
        0
    } else {
        run.page.sheet_page()
    };
    let chosen = pages.iter().position(|(at, _)| *at == page).unwrap_or(0);
    let numbers: Vec<usize> = pages.iter().map(|(at, _)| *at).collect();
    column = column
        .child(
            kit::Segmented::new(
                "run-sheet-pages",
                pages.iter().map(|(_, words)| *words).collect::<Vec<_>>(),
                chosen,
            )
            // The sheet's pages keep one line beside the run.
            .small()
            .on_select(kit::on_edit(cx, move |root, at: &usize| {
                if let Some(run) = root.app.encounters.run_mut()
                    && let Some(page) = numbers.get(*at)
                {
                    run.page.show_sheet_page(*page);
                }
            })),
        )
        .when(page != 2, |column| column.child(kit::rule()));
    if page == 2 {
        column = column
            .child(crate::gui::pages::party::sheet::SpellHost::Run.field(root, record, false, cx));
    }
    let reader = Reader {
        key: "run",
        entries: crate::gui::pages::party::sheet::entries(root, record, page),
        search: String::new(),
        roller: Some(index),
        actions: (page == 1).then(|| {
            let spells = crate::gui::pages::party::sheet::entries(root, record, 2);
            tile_list(run, index, &spells)
        }),
    };
    column
        .child(page_body(root, record, page, Some(&live), reader, cx))
        .into_any_element()
}

/// A linked sheet's actions as tiles, under `Attacks` on its Actions page: a press arms an
/// attack, a save or damage, or rolls a check at once; Ctrl+1 to 9 arm them too. Under the armed
/// tile: what to do next and its actions (`rolls::tiles`, `armed_view`). A stat block's tiles are
/// the entry view's (`stat_block`).
fn tile_list(
    run: &Run,
    index: usize,
    spells: &[splat_party::party::SheetEntry],
) -> (usize, AnyElement) {
    let c = colors();
    let chips = run.chips(index);
    let count = chips.len();
    if chips.is_empty() {
        return (0, div().into_any_element());
    }
    let armed = run.armed_view().filter(|_| run.panel_row() == index);
    let name = run.state().participants[index].name.clone();
    let mut column = kit::v_flex().gap(theme::XS);
    let mut spell_for = vec![None; count];
    for entry in spells {
        if let splat_party::party::SheetBody::Spell(display) = &entry.body
            && let Some(slot) = entry.attack.and_then(|at| spell_for.get_mut(at))
        {
            *slot = Some(display);
        }
    }
    for (at, chip) in chips.into_iter().enumerate() {
        let (detail, facts) = rolls::tile_words(&chip);
        let marked = armed.as_ref().is_some_and(|view| view.marks(&chip));
        let id = ElementId::Name(format!("run-tile-{}", chip_key(run, index, at, &chip)).into());
        let style = kit::action_tile::appearance(marked);
        let ask = chip_ask(&chip, index, &name);
        let tile = div()
            .id(id.clone())
            .role(gpui::Role::Button)
            .aria_label(chip.label.clone())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(theme::S)
            .map(|tile| style.frame(tile))
            .child(
                kit::h_flex()
                    .gap(theme::XS)
                    .child(kit::icon(
                        if marked {
                            icons::ARMED
                        } else {
                            rolls::icon(&chip.link)
                        },
                        Type::Body,
                        style.icon,
                    ))
                    .child(div().flex_1().min_w_0().child(kit::text::one_line(
                        style.title,
                        c.text,
                        rolls::link_label(&chip.link).to_owned(),
                    )))
                    .when(at < 9, |line| {
                        line.child(kit::text(Type::Small, c.faint, format!("Ctrl+{}", at + 1)))
                    }),
            )
            .child(kit::secondary_text(detail.clone()))
            .children(facts.clone().map(kit::secondary_text))
            .on_click(kit::roll_link::press(ask.clone(), None));
        let tile = kit::roll_link::modes(
            tile.relative(),
            id.clone(),
            ask,
            None,
            run.can_buy_advantage(index),
        );
        let tile = kit::target(tile, chip.label);
        let name = rolls::link_label(&chip.link);
        column = if let Some(display) = spell_for[at] {
            column.child(kit::action_tile::Tile::spell(
                id,
                tile,
                name.to_owned(),
                display.clone(),
                kit::spell::Preview {
                    action: kit::spell::Action::Target,
                    roll: Some(detail),
                    hint: rolls::with_mode_hint(&chip.link, String::new()),
                },
            ))
        } else {
            let tile =
                kit::WithTooltip::with_tooltip(tile, rolls::with_mode_hint(&chip.link, chip.text));
            column.child(kit::focus::stop(tile, id, None, kit::focus::Ring::Edge))
        };
    }
    (count, column.into_any_element())
}

/// A reload can move shortcuts. Keyboard focus must never follow a slot to another spell.
fn chip_key(run: &Run, row: usize, at: usize, chip: &rolls::Chip) -> String {
    let owner = &run.state().participants[row].key;
    let label = &chip.label;
    match chip.spell_occurrence {
        Some(spell) => format!(
            "{owner}-{}-{}-{}-{label}",
            spell.paragraph, spell.line, spell.item
        ),
        None => format!("{owner}-{at}-{label}"),
    }
}

/// Capture the participant and spell occurrence before a different reader draws.
fn chip_ask(chip: &rolls::Chip, row: usize, entry: &str) -> Ask {
    Ask {
        roller: Some(row),
        ..Ask::action(
            None,
            &rolls::RollSource::text(entry),
            chip.link.clone(),
            chip.spell_occurrence,
        )
    }
}

/// A roll has the same place on a sheet and a stat block. Save hints have two
/// lines and a row of actions, even before the first target is chosen.
fn action_status(run: &Run, actions: bool, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let actor = run.panel_row();
    let sheet = run.sheet.is_some() && run.sheet_for == Some(actor);
    let mut feedback = super::dock::amount_feedback(run, Panel::Reference, cx);
    let armed = run.armed_view();
    let actions = armed.is_some() || actions;
    let slot = kit::v_flex().when(actions, |column| {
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
        let mut line = kit::h_flex()
            .flex_wrap()
            .gap(theme::S)
            .pl(theme::S)
            .child(armed_controls(&armed, cx));
        let mut detail = kit::h_flex().gap(theme::XS);
        if actor != run.page.selected() {
            let kind = if sheet { "sheet" } else { "stat block" };
            let label = format!("{} · {kind}", run.state().participants[actor].shown_name());
            detail = detail.child(kit::target(
                div()
                    .id("run-actor")
                    .min_w_0()
                    .flex_1()
                    .child(kit::text::one_line(Type::Small, c.accent, label.clone()))
                    .with_tooltip(label.clone()),
                label,
            ));
        }
        if run.hit_offer().is_some() {
            line = line.children(feedback);
        } else {
            detail = detail.children(feedback);
        }
        return slot.child(hint.pb(theme::XS)).child(line).child(detail);
    }
    if let Some(roll) = run.card_roll() {
        let total = roll.total;
        return slot.children(feedback).child(
            kit::h_flex()
                .gap(theme::S)
                .child(
                    kit::text(Type::Strong, c.text, roll.headline())
                        .id("run-card-roll")
                        .flex_1()
                        .min_w_0()
                        .with_tooltip(roll.line()),
                )
                .when(run.copyable_roll() == Some(total), |line| {
                    let mut menu = kit::MenuButton::new(
                        "run-transfer-menu",
                        kit::Button::secondary("run-transfer", format!("Apply {total} to…"))
                            .density(Density::Read)
                            .hint("Choose who gets this damage. Enter applies it."),
                    );
                    for &index in &run.state().order {
                        let target = run.shown_row(index);
                        let p = &run.state().participants[index];
                        let name = p.shown_name();
                        let item = kit::MenuItem::keyed(p.key.clone(), name.clone())
                            .accessible_name(format!("Put {total} in Amount for {name}"))
                            .on_click(on_run(cx, move |run| run.copy_roll(total, target)));
                        menu = menu.item(item);
                    }
                    line.child(menu)
                }),
        );
    }
    if let Some(feedback) = feedback {
        return slot.child(feedback);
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

/// The action tiles as one line above the dock while Lookup or Notes hide the panel
/// (`compact_actions`): `Death saves` first where the panel has them.
pub(super) fn compact_actions(
    run: &Run,
    mut room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let row = run.panel_row();
    let actor = &run.state().participants[row];
    if let Some(armed) = run.armed_view() {
        let name = actor.shown_name();
        let mode = match run.target_mode() {
            Some(Mode::Advantage) => " · Advantage",
            Some(Mode::Disadvantage) => " · Disadvantage",
            _ => "",
        };
        let title = format!("{name} · {}{mode}", rolls::link_label(&armed.link));
        let player_target = armed
            .actions
            .iter()
            .any(|(_, action)| *action == rolls::ArmedAction::RollForThem);
        let has_amount = !run.amount().trim().is_empty();
        if (armed.actions.len() == 1 || player_target)
            && run.hit_offer().is_none()
            && !(has_amount && run.save_caster().is_some())
        {
            let hint = if has_amount {
                "Enter applies Amount."
            } else if player_target {
                "Type the damage."
            } else if run.save_caster().is_some() {
                "Click each target."
            } else {
                "Click a target."
            };
            return kit::h_flex()
                .gap(theme::S)
                .flex_none()
                .min_h(px(rolls::BAR_BUTTONS + 4.0))
                .child(
                    div()
                        .id("run-compact-armed")
                        .min_w_0()
                        .flex_1()
                        .child(kit::text::one_line(
                            Type::Strong,
                            colors().text,
                            title.clone(),
                        ))
                        .with_tooltip(title),
                )
                .child(
                    kit::secondary_text(hint)
                        .id("run-compact-hint")
                        .with_tooltip(armed.status.clone()),
                )
                .child(armed_controls(&armed, cx))
                .into_any_element();
        }
        return kit::v_flex()
            .flex_none()
            .gap(theme::XS)
            .py(theme::XS)
            .child(
                div()
                    .id("run-compact-armed")
                    .min_w_0()
                    .child(kit::text::one_line(
                        Type::Strong,
                        colors().text,
                        title.clone(),
                    ))
                    .with_tooltip(title),
            )
            .child(kit::roll_link::armed_hint(&armed).pl(theme::S))
            .child(div().pl(theme::S).child(armed_controls(&armed, cx)))
            .into_any_element();
    }
    let chips = run.chips(row);
    let death_saves = run.state().participants[run.page.selected()].shows_death_saves();
    let mut line = kit::h_flex()
        .relative()
        .child(kit::markdown::select::entry(
            ("run-compact", row),
            Some(crate::lookup::NoteFile::of(&actor.definition)),
        ))
        .gap(theme::XS)
        .h(px(rolls::BAR_BUTTONS + 4.0))
        .flex_none();
    if death_saves {
        let saves = kit::Button::quiet("run-compact-death-saves", "Death saves")
            .density(Density::Read)
            .on_click(on_run(cx, |run| run.page.request_close_lookup()));
        room -= saves.leading_width(window) + theme::XS;
        line = line.child(kit::button::toolbar(saves));
    }
    // Keep the longest prefix of whole buttons that leaves room for the menu, if needed.
    let action = |id, chip: &rolls::Chip| {
        kit::Button::secondary(id, chip.label.clone())
            .icon(rolls::icon(&chip.link))
            .density(Density::Read)
    };
    let more = |count| {
        let words = format!("+{}", crate::design::count(count, "action", "actions"));
        kit::Button::secondary("run-compact-more", words)
            .hint("Show the other actions")
            .density(Density::Read)
    };
    let mut shown = 0;
    for (at, chip) in chips.iter().enumerate() {
        room -= action(ElementId::Name("measure".into()), chip).width(window);
        if room < px(0.0) {
            break;
        }
        room -= theme::XS;
        let left = chips.len() - at - 1;
        if left == 0 || more(left).width(window) <= room {
            shown = at + 1;
        }
    }
    for (at, chip) in chips.iter().take(shown).enumerate() {
        let id = ElementId::Name(format!("run-compact-{}", chip_key(run, row, at, chip)).into());
        line = line.child(kit::roll_link::button(
            action(id, chip).hint(rolls::with_mode_hint(&chip.link, chip.text.clone())),
            chip_ask(chip, row, &actor.name),
            run.can_buy_advantage(row),
        ));
    }
    if shown < chips.len() {
        let mut menu = kit::MenuButton::new(("run-compact-menu", row), more(chips.len() - shown));
        for (at, chip) in chips.iter().enumerate().skip(shown) {
            let mut item =
                kit::MenuItem::keyed(chip_key(run, row, at, chip), chip.label.clone()).on_click(
                    kit::roll_link::press(chip_ask(chip, row, &actor.name), None),
                );
            if at < 9 {
                item = item.key(format!("Ctrl+{}", at + 1));
            }
            menu = menu.item(item);
        }
        line = line.child(menu);
    }
    line.child(kit::markdown::select::end()).into_any_element()
}

/// The Conditions tab (`conditions_tab`): the official conditions as toggles, the Exhaustion
/// level, the other effects with their Remove, the `Other effect…` field and its help.
fn conditions(
    run: &Run,
    index: usize,
    width: Pixels,
    focus: &[gpui::FocusHandle],
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let width = width.min(theme::FORM_WIDTH);
    let choice_width = if width >= px(280.0) {
        (width - theme::XS) / 2.0
    } else {
        width
    };
    let columns = if choice_width == width { 1 } else { 2 };
    let mut grid = kit::flex_row()
        .on_key_down(super::keys::listener(cx, move |root, event, window, cx| {
            let key = &event.keystroke;
            if key.modifiers.modified() {
                return;
            }
            let handles = &root.pages.run.conditions_focus;
            let Some(at) = handles.iter().position(|handle| handle.is_focused(window)) else {
                return;
            };
            let next = match key.key.as_str() {
                "up" => at.checked_sub(columns).unwrap_or(at),
                "down" => at + columns,
                "left" => at.saturating_sub(1),
                "right" => at + 1,
                _ => {
                    let names = splat_party::combat_sync::CONDITIONS;
                    let Some(next) = kit::focus::type_ahead(key, at, names.len(), |row| {
                        kit::focus::initial(names[row].1)
                    }) else {
                        return;
                    };
                    next
                }
            };
            if let Some(handle) = handles.get(next) {
                window.focus(handle, cx);
            }
            cx.stop_propagation();
        }))
        .flex_wrap()
        .gap(theme::XS)
        .max_w(theme::FORM_WIDTH);
    let name_of = |key: &str| {
        run.state()
            .participants
            .iter()
            .find(|other| other.key == key)
            .map(Participant::shown_name)
    };
    for (at, (_, name)) in splat_party::combat_sync::CONDITIONS.iter().enumerate() {
        let (condition, command) = view::condition_toggle(p, index, name);
        let selected = condition.is_some();
        let counted = condition.filter(|condition| condition.count().is_some());
        let shown = counted.map_or_else(|| (*name).to_owned(), |condition| condition.words());
        let clock = counted.and_then(|condition| condition.clock_words(name_of));
        grid = grid.child(
            kit::v_flex()
                .w(choice_width)
                .flex_none()
                .items_start()
                .child(
                    kit::Button::quiet(
                        ElementId::Name(format!("run-condition-{name}").into()),
                        shown,
                    )
                    .icon(if selected { icons::OK } else { icons::ADD })
                    .name(*name)
                    .density(Density::Read)
                    .selected(selected)
                    .focus_handle(&focus[at])
                    .on_click(on_command(cx, command)),
                )
                .children(clock.map(kit::secondary_text)),
        );
    }
    let mut column = kit::v_flex().gap(theme::XS).child(grid);
    let custom = view::other_effects(p, name_of);
    // One Exhaustion level, a stepper: each step replaces the last.
    if let Some(at) = p
        .conditions
        .iter()
        .position(|c| c.name().starts_with("Exhaustion"))
    {
        let level = view::exhaustion_level(p.conditions[at].name());
        column = column.child(
            kit::h_flex()
                .gap(theme::S)
                .child(kit::body_text("Exhaustion level"))
                .child(
                    kit::IconButton::new(
                        "run-exhaustion-down",
                        icons::SUBTRACT,
                        "Lower exhaustion",
                    )
                    .on_click(on_run(cx, move |run| {
                        run.step_exhaustion(index, view::ExhaustionStep::Lower);
                    })),
                )
                .child(kit::text(Type::Strong, c.text, level.to_string()))
                .child(
                    kit::IconButton::new("run-exhaustion-up", icons::ADD, "Raise exhaustion")
                        .blocked(view::raise_exhaustion_blocked(level))
                        .on_click(on_run(cx, move |run| {
                            run.step_exhaustion(index, view::ExhaustionStep::Raise);
                        })),
                ),
        );
    }
    column = column.child(kit::group_heading("Other effects", 0, false));
    if !custom.is_empty() {
        for (at, words) in custom {
            column = column.child(
                kit::h_flex()
                    .gap(theme::S)
                    .min_h(Density::Read.control())
                    .child(div().flex_1().min_w_0().child(kit::body_text(words)))
                    .child(
                        kit::Button::quiet(
                            ElementId::Name(format!("run-effect-remove-{at}").into()),
                            "Remove",
                        )
                        .density(Density::Read)
                        .on_click(on_command(cx, Command::RemoveCondition(index, at))),
                    ),
            );
        }
    }
    let key = p.key.clone();
    let draft = run
        .effect_fields
        .get(&key)
        .map(|field| field.words.clone())
        .unwrap_or_default();
    let add = {
        let key = key.clone();
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.submit_effect(&key, false);
            }
            cx.notify();
        }
    };
    let add_click = add.clone();
    let typing = key.clone();
    let escaping = key.clone();
    column = column
        .child(
            kit::h_flex()
                .gap(theme::XS)
                .max_w(theme::FORM_WIDTH)
                .child(
                    div().key_context("RunField").flex_1().child(
                        kit::TextField::new(
                            ElementId::Name(format!("run-other-effect-{key}").into()),
                            draft.clone(),
                        )
                        .placeholder("Other effect…")
                        .name("Other effect")
                        .focus(run.page.wants_row(&key, RowFocus::OtherEffect))
                        .on_change(kit::on_edit(cx, move |root, words: &str| {
                            if let Some(run) = root.app.encounters.run_mut() {
                                run.effect_fields
                                    .entry(typing.clone())
                                    .or_default()
                                    .edit(words);
                            }
                        }))
                        .on_enter(super::plain(cx, move |root, _, cx| add(root, cx)))
                        // Escape clears the participant's draft, as in the dock's field.
                        .on_escape(super::plain(cx, move |root, _, cx| {
                            if let Some(run) = root.app.encounters.run_mut() {
                                run.effect_fields.remove(&escaping);
                                run.page.focus = (run.state().phase == Phase::Running)
                                    .then_some(FocusTarget::Amount);
                            }
                            cx.notify();
                        })),
                    ),
                )
                .child(
                    kit::Button::secondary("run-other-effect-add", "Add")
                        .density(Density::Read)
                        .blocked(draft.trim().is_empty().then_some("Type an effect first."))
                        .on_click(cx.listener(
                            move |root: &mut SplatRoot, _: &ClickEvent, _, cx| add_click(root, cx),
                        )),
                ),
        )
        .children(
            run.effect_fields
                .get(&key)
                .and_then(|field| field.error.clone())
                .map(|words| kit::text(Type::Small, c.result.warning, words)),
        )
        .child(
            kit::help(view::CONDITIONS_HELP)
                .id("run-conditions-help")
                .with_tooltip(view::CONDITIONS_HINT),
        );
    column.into_any_element()
}

/// The label and its gap before a stepper, shared by local and linked corrections.
const CORRECTION_LABEL: Pixels = px(114.0);

/// The Correct tab (`record_tab`): HP, initiative, the DM's notes and the sheet's sync.
fn record(
    run: &Run,
    index: usize,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let sheet_decides = run.syncs().get(&index).is_some_and(|sync| sync.ready());
    // One well for every value of the tab, from its longest value (three digits and a sign at
    // least), so the values and their Clear start at one x (FI5).
    let setup = run.state().phase == Phase::Setup;
    let longest = [p.hp(), p.max_hp, p.initiative_bonus.filter(|_| setup)]
        .into_iter()
        .flatten()
        .map(kit::stepper::digits)
        .max()
        .unwrap_or(1);
    let well = kit::stepper::well_for(window, longest.max(3) + 1);
    let mut column = kit::v_flex().gap(theme::S).max_w(theme::FORM_WIDTH);
    column = column
        .child(kit::group_heading("HP", 0, true))
        .when(sheet_decides, |column| {
            column.child(kit::help(format!(
                "Current HP syncs with {} on D&D Beyond.",
                p.shown_name()
            )))
        })
        .child(number_row(
            "Current HP",
            ElementId::Name(format!("run-correct-hp-{}", p.key).into()),
            p.hp(),
            // Each HP field's range follows the other value, so neither Enter nor a step makes
            // a pair that cannot be (current above maximum).
            (
                0..=p.max_hp.unwrap_or(1_000_000),
                false,
                setup || !p.present,
            ),
            false,
            well,
            cx,
            move |run, value| {
                let max = run.state().participants[index].max_hp;
                Command::Health(index, value, max)
            },
        ))
        .child(number_row(
            "Maximum HP",
            ElementId::Name(format!("run-correct-max-{}", p.key).into()),
            p.max_hp,
            (
                p.hp().unwrap_or(1).max(1)..=1_000_000,
                false,
                setup || !p.present,
            ),
            sheet_decides,
            well,
            cx,
            move |run, value| {
                let hp = run.state().participants[index].hp();
                Command::Health(index, hp, value)
            },
        ))
        .when(sheet_decides, |column| {
            column.child(kit::help(MAX_FROM_SHEET))
        })
        .when(setup, |column| column.child(heal_row(run, index, cx)));
    let synced = run
        .syncs()
        .get(&index)
        .filter(|sync| sync.ready() && (run.connected || run.simulate_connection))
        .and_then(|sync| sync_editor::run_life(index, sync, (CORRECTION_LABEL, well), window, cx));
    if let Some(fields) = synced {
        column = column.child(fields);
    } else {
        column = column.child(number_row(
            "Temporary HP",
            ElementId::Name(format!("run-correct-temp-{}", p.key).into()),
            Some(p.temporary_hp),
            (0..=1_000_000, false, false),
            false,
            well,
            cx,
            move |_, value| Command::TempHp(index, value.unwrap_or_default()),
        ));
        if p.shows_death_saves() {
            column = column.child(kit::group_heading("Death saves", 0, false));
            for (label, count, success) in [
                ("Successes", p.successes, true),
                ("Failures", p.failures, false),
            ] {
                column = column.child(number_row(
                    label,
                    ElementId::Name(format!("run-correct-{label}-{}", p.key).into()),
                    Some(i64::from(count)),
                    (0..=3, false, false),
                    false,
                    well,
                    cx,
                    move |run, value| {
                        // Use the other count at commit, even after another step.
                        let participant = &run.state().participants[index];
                        let value = value.unwrap_or_default() as u8;
                        if success {
                            Command::DeathSaves(index, value, participant.failures)
                        } else {
                            Command::DeathSaves(index, participant.successes, value)
                        }
                    },
                ));
            }
        }
    }
    column = column
        .child(kit::help(
            "You resolve conditions, Concentration, death saves and recovery. Zero HP does not remove a turn.",
        ))
        .child(kit::group_heading("Initiative", 0, false));
    if run.state().phase == Phase::Setup {
        // M0169: a modifier, so the signed stepper (`+2`, `−1`; reads `-1` too).
        column = column.child(number_row(
            "Initiative bonus",
            ElementId::Name(format!("run-correct-bonus-{}", p.key).into()),
            p.initiative_bonus,
            (-1_000..=1_000, true, true),
            false,
            well,
            cx,
            move |_, value| Command::Bonus(index, value),
        ));
    } else {
        let (words, color) = if p.initiative.is_none() {
            (
                "No initiative yet: last in the order until you set it. The current turn stays.",
                c.result.warning,
            )
        } else if run.current() == Some(index) {
            (
                "The turn stays. If the new total moves this row, it moves when its turn ends.",
                c.muted,
            )
        } else {
            ("This row moves. The current turn stays.", c.muted)
        };
        let text = run.correct_total_text(index);
        let total = crate::design::parse_signed(&text);
        let invalid = Run::invalid_total(&text);
        let reason = if invalid {
            Some("Enter a whole number.")
        } else if total.is_none() || total == p.initiative {
            Some("Type a new total first.")
        } else {
            None
        };
        let set = move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.submit_correct_total(index);
            }
            cx.notify();
        };
        column = column
            .child(
                kit::wrapping_row()
                    .gap(theme::XS)
                    .child(
                        div()
                            .w(CORRECTION_LABEL - theme::XS + kit::stepper::well_offset())
                            .child(kit::secondary_text("Initiative")),
                    )
                    .child(
                        div()
                            .key_context("RunField")
                            .w(kit::stepper::well_for(window, 3))
                            .child(
                                kit::TextField::new(
                                    ElementId::Name(
                                        format!("run-correct-initiative-{}", p.key).into(),
                                    ),
                                    text,
                                )
                                .placeholder("Total")
                                .focus_selected(run.page.wants_row(&p.key, RowFocus::CorrectTotal))
                                .name(format!("Initiative for {}", p.name))
                                .on_change(kit::on_edit(cx, move |root, words: &str| {
                                    if let Some(run) = root.app.encounters.run_mut() {
                                        run.edit_correct_total(index, words);
                                    }
                                }))
                                .on_enter(super::plain(cx, move |root, _, cx| set(root, cx))),
                            ),
                    )
                    .child(
                        kit::Button::secondary("run-set-initiative", "Set initiative")
                            .density(Density::Read)
                            .blocked(reason)
                            .on_click(cx.listener(
                                move |root: &mut SplatRoot, _: &ClickEvent, _, cx| set(root, cx),
                            )),
                    ),
            )
            .child(if invalid {
                kit::text(Type::Small, c.result.warning, "Enter a whole number.")
            } else {
                kit::text(Type::Small, color, words)
            });
    }
    // A short tag that matches a miniature, shown on the row.
    column = column.child(tag_row(run, index, cx));
    // The DM's notes on this participant.
    let note_text = run.note_fields.get(&p.key).cloned().unwrap_or_default();
    let empty = note_text.trim().is_empty();
    let note_key = p.key.clone();
    let add_key = p.key.clone();
    let enter_key = p.key.clone();
    column = column
        .child(kit::group_heading("DM notes", 0, false))
        .child(
            kit::h_flex()
                .gap(theme::XS)
                .child(
                    div().key_context("RunField").flex_1().min_w_0().child(
                        kit::TextField::new(
                            ElementId::Name(format!("run-note-{}", p.key).into()),
                            note_text,
                        )
                        .placeholder("What happened")
                        .name("DM note")
                        .focus(run.page.wants_row(&p.key, RowFocus::Note))
                        .on_change(kit::on_edit(cx, move |root, words: &str| {
                            if let Some(run) = root.app.encounters.run_mut() {
                                run.note_fields.insert(note_key.clone(), words.to_owned());
                            }
                        }))
                        .on_enter(super::plain(cx, move |root, _, cx| {
                            if let Some(run) = root.app.encounters.run_mut() {
                                submit_note(run, index, &enter_key);
                            }
                            cx.notify();
                        })),
                    ),
                )
                .child(
                    kit::Button::secondary("run-add-note", "Add note")
                        .density(Density::Read)
                        .blocked(empty.then_some("Type a note first."))
                        .on_click(on_run(cx, move |run| submit_note(run, index, &add_key))),
                ),
        );
    if !p.notes.is_empty() {
        column = column
            .child(kit::secondary_text("Notes so far"))
            .child(kit::body_text(p.notes.clone()));
    }
    if p.definition.fields.contains_key("splat_external") {
        column = column
            .child(kit::group_heading("D&D Beyond combat sync", 0, false))
            .child(sync_settings(run, index, window, cx));
    }
    column.into_any_element()
}

/// Check the field and its owner at the press, for Enter and Add note alike.
fn submit_note(run: &mut Run, index: usize, key: &str) {
    if run.ended()
        || !run
            .state()
            .participants
            .get(index)
            .is_some_and(|p| p.key == key)
    {
        return;
    }
    if let Some(note) = run
        .note_fields
        .get(key)
        .filter(|note| !note.trim().is_empty())
    {
        run.run_command(Command::Note(index, note.clone()));
    }
}

/// One value of Correct that may be unknown (`optional_number`): its label, then its value in
/// the shared stepper (`signed` for a modifier) with `Clear`, or `Unknown` and `Enter` while it
/// has none. A typed number is one step, on Enter or when the well loses the keyboard; − and +
/// are a step each.
/// Setup's `Heal` in Correct: an amount, then Enter or `Heal`, for a heal before combat (a
/// short rest). The step is the run's (`heal_in_setup`), so Undo takes it back.
fn heal_row(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let p = &run.state().participants[index];
    let key = p.key.clone();
    let typed = run.heal_fields.get(&key).cloned().unwrap_or_default();
    let heal = {
        let key = key.clone();
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.heal_in_setup(&key);
            }
            cx.notify();
        }
    };
    let heal_click = heal.clone();
    let typing = key.clone();
    let escaping = key;
    // The button and Enter act on one check (`setup_heal`).
    let refused = run.setup_heal(&p.key).err();
    kit::h_flex()
        .gap(theme::XS)
        .child(div().w(px(110.0)).child(kit::secondary_text("Heal")))
        .child(
            div().key_context("RunField").w(px(72.0)).child(
                kit::TextField::new(
                    ElementId::Name(format!("run-correct-heal-{}", p.key).into()),
                    typed,
                )
                .placeholder("Amount")
                .name(format!("Heal {} by", p.name))
                .focus(run.page.wants_row(&p.key, RowFocus::Heal))
                .on_change(kit::on_edit(cx, move |root, words: &str| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.heal_fields.insert(typing.clone(), words.to_owned());
                    }
                }))
                .on_enter(super::plain(cx, move |root, _, cx| heal(root, cx)))
                .on_escape(super::plain(cx, move |root, _, cx| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.heal_fields.remove(&escaping);
                    }
                    cx.notify();
                })),
            ),
        )
        .child(
            kit::Button::secondary(
                ElementId::Name(format!("run-correct-heal-button-{}", p.key).into()),
                "Heal",
            )
            .name(format!("Heal {}", p.name))
            .density(Density::Read)
            .blocked(refused)
            .on_click(
                cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                    heal_click(root, cx)
                }),
            ),
        )
}

/// Correct's `Tag`: the row's tag, kept by the run (`Run::set_tag`). Enter or `Set tag` sets
/// the words typed; empty words take the tag away; Escape drops the words typed.
fn tag_row(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    let p = &run.state().participants[index];
    let key = p.key.clone();
    let typed = run.tag_fields.get(&key).cloned();
    let unchanged = typed.as_deref().is_none_or(|words| words.trim() == p.tag);
    let set = {
        let key = key.clone();
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.set_tag(&key);
            }
            cx.notify();
        }
    };
    let set_click = set.clone();
    let typing = key.clone();
    let escaping = key;
    kit::h_flex()
        .gap(theme::XS)
        .child(
            div()
                .w(px(110.0))
                .child(kit::text(Type::Small, c.muted, "Tag")),
        )
        .child(
            div().key_context("RunField").w(px(160.0)).child(
                kit::TextField::new(
                    ElementId::Name(format!("run-correct-tag-{}", p.key).into()),
                    typed.unwrap_or_else(|| p.tag.clone()),
                )
                .placeholder("Red base")
                .name(format!("Tag for {}", p.name))
                .focus(run.page.wants_row(&p.key, RowFocus::Tag))
                .on_change(
                    cx.listener(move |root: &mut SplatRoot, words: &str, _, cx| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            run.tag_fields.insert(typing.clone(), words.to_owned());
                        }
                        cx.notify();
                    }),
                )
                .on_enter(super::plain(cx, move |root, _, cx| set(root, cx)))
                .on_escape(super::plain(cx, move |root, _, cx| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.tag_fields.remove(&escaping);
                    }
                    cx.notify();
                })),
            ),
        )
        .child(
            kit::Button::secondary(
                ElementId::Name(format!("run-correct-tag-button-{}", p.key).into()),
                "Set tag",
            )
            .name(format!("Set the tag for {}", p.name))
            .density(Density::Read)
            .blocked(unchanged.then_some("Type a new tag first."))
            .on_click(
                cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| set_click(root, cx)),
            ),
        )
}

#[allow(clippy::too_many_arguments)]
fn number_row(
    label: &'static str,
    id: ElementId,
    value: Option<i64>,
    (range, signed, can_clear): (std::ops::RangeInclusive<i64>, bool, bool),
    locked: bool,
    well: Pixels,
    cx: &mut Context<SplatRoot>,
    make: impl Fn(&Run, Option<i64>) -> Command + 'static,
) -> impl IntoElement {
    let make = std::rc::Rc::new(make);
    let set = |to: Option<i64>| {
        let make = make.clone();
        move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            if let Some(run) = root.app.encounters.run_mut() {
                let command = make(run, to);
                run.run_command(command);
            }
            cx.notify();
        }
    };
    let row = kit::h_flex().gap(theme::XS).child(
        div()
            .w(CORRECTION_LABEL - theme::XS)
            .flex_none()
            .child(kit::secondary_text(label)),
    );
    match value {
        Some(number) => {
            let mut stepper = kit::Stepper::new(id, label, number, range)
                .well(well)
                .blocked(locked.then_some(MAX_FROM_SHEET))
                .on_enter_or_leave({
                    let make = make.clone();
                    kit::on_edit(cx, move |root, to: &i64| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            let command = make(run, Some(*to));
                            run.run_command(command);
                        }
                    })
                });
            if signed {
                stepper = stepper.signed();
            }
            let clear = set(None);
            row.child(div().key_context("RunField").child(stepper))
                .when(can_clear, |row| {
                    row.child(
                        kit::Button::quiet(
                            ElementId::NamedChild(
                                std::sync::Arc::new(ElementId::Name(label.into())),
                                "clear".into(),
                            ),
                            "Clear",
                        )
                        .name(format!("Clear {label}"))
                        .density(Density::Read)
                        .blocked(locked.then_some(MAX_FROM_SHEET))
                        .on_click(cx.listener(move |root, _, _, cx| clear(root, cx))),
                    )
                })
        }
        None => {
            let enter = set(Some((*range.start()).max(0)));
            row.child(kit::secondary_text("Unknown")).child(
                kit::Button::quiet(
                    ElementId::NamedChild(
                        std::sync::Arc::new(ElementId::Name(label.into())),
                        "enter".into(),
                    ),
                    "Set",
                )
                .name(format!("Set {label}"))
                .density(Density::Read)
                .blocked(locked.then_some(MAX_FROM_SHEET))
                .on_click(cx.listener(move |root, _, _, cx| enter(root, cx))),
            )
        }
    }
}

/// A sheet's sync in Correct (`CombatSync::show`): the same sync editor as the Party page's
/// sheet (`party::sync_editor`), for this row's sync. The fight owns the switch.
fn sync_settings(
    run: &Run,
    index: usize,
    window: &gpui::Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let connected = run.connected || run.simulate_connection;
    let sync = run.syncs().get(&index);
    if !connected {
        return kit::v_flex()
            .gap(theme::XS)
            .child(
                kit::Link::new("run-sync-connect", "Connect D&D Beyond")
                    .on_click(on_run(cx, |run| run.page.request_sign_in())),
            )
            .into_any_element();
    }
    sync_editor::panel(
        sync_editor::Host::Run(index),
        sync,
        &run.state().participants[index].shown_name(),
        None,
        window,
        cx,
    )
}

/// The extra column follows the header's Log and Prep tabs. Otherwise it
/// shows at most a screenful of recent entries, without moving the full Log's
/// scroll position or drawing another set of controls.
pub(super) fn reading_column(
    root: &SplatRoot,
    run: &Run,
    width: Pixels,
    height: Pixels,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let (id, top) = match run.page.panel() {
        Panel::Log | Panel::Encounter => (
            body_id(run, run.page.panel(), run.page.selected()),
            heading(run.page.panel(), cx),
        ),
        _ => (
            format!("run-recent-log-{}", run.id()),
            kit::h_flex()
                .min_h(Density::Read.control())
                .child(kit::text(Type::Heading, colors().text, "Recent log")),
        ),
    };
    let scroll = root.pages.run.panel_scroll(&id);
    let body = match run.page.panel() {
        Panel::Log => log(&root.pages.run, run, cx),
        Panel::Encounter => prep(run, &scroll, cx),
        _ => {
            let rows = (f32::from(height) / f32::from(Type::Small.line_px())).ceil() as usize;
            log_lines(run, rows, None)
        }
    };
    kit::target(
        kit::tabs::scope(kit::v_flex(), "run-panel-fight-tabs")
            .w(width)
            .flex_none()
            .h_full()
            .pl(theme::L)
            .border_l(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .child(
                kit::Pane::new(ElementId::Name(id.into()))
                    .flush()
                    .scroll(&scroll)
                    .header(top.pb(theme::S))
                    .child(body),
            ),
        "Run reading column",
    )
}

/// The Log, newest first, under `Copy log`, which copies it oldest first (`Run::log_text`).
pub(super) fn log(page: &super::State, run: &Run, cx: &mut Context<SplatRoot>) -> AnyElement {
    let button = page
        .copy_button(run, super::CopyOf::Log(run.state().log.len()), cx)
        .hint("Copy the whole Log as text, oldest first.");
    let copy = kit::button::inset_toolbar(button);
    log_lines(run, run.state().log.len(), Some(copy.into_any_element()))
}

fn log_lines(run: &Run, count: usize, copy: Option<AnyElement>) -> AnyElement {
    if run.state().log.is_empty() {
        return kit::empty_state(
            icons::SESSIONS,
            "No log entries yet",
            "Start round 1 or open Correct to add a note.",
            None::<AnyElement>,
        )
        .into_any_element();
    }
    let c = colors();
    kit::v_flex()
        .gap(px(2.0))
        .children(copy)
        .children(
            run.state()
                .log
                .iter()
                .rev()
                .take(count)
                .map(|line| kit::text(Type::Small, c.text, line.clone())),
        )
        .into_any_element()
}

/// Prep links use their own column in every phase, including Results.
pub(super) fn prep(
    run: &Run,
    scroll: &gpui::ScrollHandle,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (prep, technical) = run.prep();
    let mut column = kit::v_flex().gap(theme::XS);
    let edit = run.source.map(|id| {
        kit::v_flex()
            .when(!prep.is_empty(), |column| column.pl(theme::S))
            .items_start()
            .child(kit::button::line([kit::Button::quiet(
                "run-edit-encounter",
                "Open in Encounters",
            )
            .hint("Edit the encounter. Press Alt+Left to return to the fight.")
            .on_click(kit::clicked(cx, move |root| {
                root.ctx.set(crate::requests::EDIT_RUN_ENCOUNTER, id);
                if let Some(run) = root.app.encounters.run_mut() {
                    run.prep_refusal = None;
                }
            }))]))
            .children(
                run.prep_refusal
                    .as_ref()
                    .map(|refusal| kit::secondary_text(refusal.reason().to_owned())),
            )
            .into_any_element()
    });
    if prep.is_empty() {
        let (heading, hint) = if edit.is_some() {
            (
                "No prep notes yet",
                "Add read-aloud text or notes when you edit the encounter.",
            )
        } else {
            (
                "No prep notes",
                "This fight did not start from a saved encounter, so it has no prep notes.",
            )
        };
        column = column.child(kit::empty_state(icons::SESSIONS, heading, hint, edit));
    } else {
        column = column
            .children(edit)
            .child(kit::text::group_label(view::READ_ALOUD, 0))
            .child(
                kit::markdown::Markdown::new("run-prep", prep.to_owned())
                    .read_note()
                    .entry("Prep")
                    .compact()
                    .jump_in(scroll),
            );
    }
    if let Some(technical) = technical {
        let technical = technical.to_owned();
        column = column.child(kit::gap(theme::M)).child(
            kit::QuietSection::new("run-prep-technical", "Technical details").child(
                kit::markdown::Markdown::new("run-prep-technical-body", technical)
                    .entry("Prep")
                    .compact()
                    .jump_in(scroll),
            ),
        );
    }
    column.into_any_element()
}

/// Arrivals (`groups_tab`) as one list that draws only the items in view
/// (`kit::virtual_list::measured_column`): its top (`arrivals_top`), then the rows of
/// `ArrivalOffer::items`, each a heading or a group. A group just chosen in Find a group comes
/// into view.
fn arrivals_list(
    root: &SplatRoot,
    run: &Run,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let offer = &run.arrival_offer;
    let state = root
        .pages
        .run
        .arrivals_list(offer.serial, 1 + offer.items().len());
    // The virtual list builds its fields after the rest of this frame.
    let focus = match run.page.focus {
        Some(FocusTarget::Arrival(target)) => Some(target),
        _ => None,
    };
    match focus {
        Some(ArrivalFocus::Search | ArrivalFocus::Hp) => state.scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: Pixels::ZERO,
        }),
        Some(ArrivalFocus::Group(id)) => {
            if let Some(at) = offer.item_of(id) {
                state.scroll_to_reveal_item(1 + at);
            }
        }
        None => {}
    }
    let entity = cx.entity().downgrade();
    kit::virtual_list::measured_column("run-arrivals", &state, move |at, window, cx| {
        entity
            .upgrade()
            .map(|root| {
                root.update(cx, |root, cx| {
                    // The top's creature matches are a key list, made while the root is free.
                    let creatures = if at == 0 {
                        creature_list(root, cx)
                    } else {
                        None
                    };
                    let Some(run) = root.app.encounters.run_mut() else {
                        return div().into_any_element();
                    };
                    match at.checked_sub(1) {
                        None => arrivals_top(run, creatures, focus, room, window, cx),
                        Some(at) => arrival_item(run, at, focus, room, window, cx),
                    }
                })
            })
            .unwrap_or_else(|| div().into_any_element())
    })
    .into_any_element()
}

/// One block for every group, no wider than a list, so the controls keep one column.
fn arrival_block(room: Pixels) -> Pixels {
    theme::LIST_MEASURE.min(room - theme::SCROLL_BAR_WIDTH)
}

/// Arrivals' top: a creature to find or make up, the party not in the fight, then `Encounter
/// groups` with Find a group over every one, or why there is none.
fn arrivals_top(
    run: &mut Run,
    creatures: Option<CreatureList>,
    focus: Option<ArrivalFocus>,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let block = arrival_block(room);
    let mut column = kit::v_flex()
        .w_full()
        .gap(theme::XS)
        .pb(theme::XS)
        .max_w(theme::LIST_MEASURE);
    column = column.child(creature_form(run, creatures, focus, window, cx));
    if run.arrival_now() == Some(crate::encounter_run::Arrival::Creature) {
        column = column.child(kit::target(
            kit::v_flex().children(arrivals_footer(super::arrival_result(run), cx)),
            "run-creature-result",
        ));
    }
    let offer = &run.arrival_offer;
    column = column.child(kit::rule()).children(party_to_join(run, cx));
    let Some(groups) = run.groups.clone() else {
        return column
            .child(kit::text::group_label("Encounter groups", 0))
            .child(kit::text(
                Type::Body,
                c.muted,
                "This campaign’s groups have not loaded yet. If this stays, the Encounters page says why.",
            ))
            .into_any_element();
    };
    if groups.is_empty() {
        return column
            .child(kit::text::group_label("Encounter groups", 0))
            .child(
                kit::wrapping_row()
                    .gap(theme::XS)
                    .child(kit::secondary_text(
                        "No groups yet. Make one on Encounters with",
                    ))
                    .child(
                        kit::Button::quiet("run-new-group", "New group")
                            .opens_form()
                            .density(Density::Read)
                            .on_click(on_run(cx, |run| run.page.request_new_group(String::new()))),
                    ),
            )
            .into_any_element();
    }
    // Every offered group is found here; one that has a row already gets the keyboard there.
    column
        .child(kit::text::group_label("Encounter groups", offer.len()))
        .when(offer.has_rows(), |column| {
            column.child(kit::help("Drag a group to the roster, or use Add."))
        })
        .child(
            kit::Picker::new(
                "run-arrival-find-group",
                "Find a group",
                group_choices(),
                cx,
            )
            .search_name("Search groups")
            .initial_search(run.page.group_search.clone())
            .create("New group")
            .placeholder("Find a group…")
            .width(block)
            .on_pick(|root, pick, _, cx| {
                if let Some(run) = root.app.encounters.run_mut() {
                    match pick {
                        kit::picker::Pick::Row(id) => {
                            run.page.group_search.clear();
                            run.pick_group(id);
                        }
                        kit::picker::Pick::Create(name) => run.page.request_new_group(name),
                        kit::picker::Pick::Clear => {}
                    }
                }
                cx.notify();
                kit::Answer::Took
            }),
        )
        .into_any_element()
}

/// Arrivals' row `at` (`ArrivalOffer::items`): a heading, or a group with its rule.
fn arrival_item(
    run: &Run,
    at: usize,
    focus: Option<ArrivalFocus>,
    room: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let item = kit::v_flex()
        .w_full()
        .gap(theme::XS)
        .pb(theme::XS)
        .max_w(theme::LIST_MEASURE);
    match run.arrival_offer.items().get(at) {
        Some(crate::encounter_run::ArrivalItem::Heading(title, count)) => item
            .child(kit::group_heading(title, *count, false))
            .into_any_element(),
        Some(crate::encounter_run::ArrivalItem::Group(group)) => item
            .child(group_row(
                run,
                group,
                focus == Some(ArrivalFocus::Group(group.id)),
                arrival_block(room),
                window,
                cx,
            ))
            .child(kit::rule())
            .into_any_element(),
        None => div().into_any_element(),
    }
}

/// Find a group's rows: every offered group by its name index (`ArrivalOffer::choices`).
fn group_choices() -> impl kit::PickerSource<SplatRoot, Key = Uuid> {
    kit::picker::Indexed::new(|root: &SplatRoot| {
        let offer = &root.app.encounters.run()?.arrival_offer;
        Some((offer.serial, offer.choices.as_ref()))
    })
    .place_label("Group")
}

/// Arrivals' party members who are not present in the fight (`members_to_join`), under their
/// heading, then a rule: each with an initiative total and Add (Enter in the total adds too), or
/// `Mark present` for one who is in the run as absent. None while every member is here.
fn party_to_join(run: &Run, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let c = colors();
    let joins = run.members_to_join();
    if joins.is_empty() {
        return None;
    }
    let mut column = kit::v_flex().gap(theme::XS).child(kit::group_heading(
        "Party not in the fight",
        joins.len(),
        false,
    ));
    for join in joins {
        let id = join.member.entry.id;
        let name = join.member.entry.name.clone();
        let add = move |root: &mut SplatRoot, cx: &mut Context<SplatRoot>| {
            let carry = root.app.encounters.carry.clone();
            if let Some(run) = root.app.encounters.run_mut() {
                run.member_joins(id, carry.as_ref());
            }
            cx.notify();
        };
        let mut line = kit::h_flex().gap(theme::XS).child(
            kit::v_flex()
                .flex_1()
                .min_w_0()
                .child(kit::text::one_line(Type::Strong, c.text, name.clone()))
                .child(kit::secondary_text(if join.absent.is_some() {
                    "Absent in this fight"
                } else {
                    "Not in this fight"
                })),
        );
        let absent = join.absent.is_some();
        let missing = join
            .absent
            .is_none_or(|index| run.state().participants[index].initiative.is_none());
        let action = if absent {
            kit::Button::quiet(
                ElementId::Name(format!("run-member-present-{id}").into()),
                "Mark present",
            )
            .name(format!("Mark {name} present"))
            .density(Density::Read)
        } else {
            kit::Button::row_add(ElementId::Name(format!("run-member-add-{id}").into()))
                .name(format!("Add {name} to the initiative list"))
        };
        let mut controls = kit::h_flex().gap(theme::XS);
        if missing {
            let typed = run.member_totals.get(&id).cloned().unwrap_or_default();
            let enter = add;
            controls = controls.child(kit::secondary_text("Initiative")).child(
                div().key_context("RunField").w(px(72.0)).flex_none().child(
                    kit::TextField::new(
                        ElementId::Name(format!("run-member-total-{id}").into()),
                        typed,
                    )
                    .placeholder(if absent { "Last" } else { "Roll" })
                    .name(format!("Initiative total for {name}"))
                    .on_change(kit::on_edit(cx, move |root, words: &str| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            run.member_totals.insert(id, words.to_owned());
                        }
                    }))
                    .on_escape(escape_arrival(cx, move |run| {
                        run.member_totals
                            .remove(&id)
                            .is_some_and(|words| !words.is_empty())
                    }))
                    .on_enter(super::plain(cx, move |root, _, cx| enter(root, cx))),
                ),
            );
        }
        controls = controls.child(action.on_click(
            cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| add(root, cx)),
        ));
        if absent && missing {
            column = column.child(line).child(controls);
            continue;
        }
        line = line.child(controls);
        column = column.child(line);
    }
    Some(column.child(kit::rule()).into_any_element())
}

/// What a drag of an Arrivals group carries: the group. Only a group whose Add runs makes one
/// (`group_row`): a group whose Add waits does not drag (`kit::drag`).
#[derive(Clone)]
pub(super) struct GroupDrag {
    pub(super) id: uuid::Uuid,
}

/// The initiative list as the place a group from Arrivals is dropped (`group_drop_zone`): while
/// a group is held over it, it says so with the accent outline (`kit::drag::Mark::Into`); a drop
/// adds the group as its Add does (`add_group_from_panel`). A group whose Add came to wait while
/// it was held does not join, and the footer says why.
pub(super) fn group_drop_zone(
    zone: gpui::Div,
    id: &'static str,
    cx: &mut Context<SplatRoot>,
) -> gpui::Stateful<gpui::Div> {
    kit::drag::target(
        zone.id(id).rounded(theme::RADIUS_CONTROL),
        |_: &GroupDrag, _: &gpui::App| true,
        |_| kit::drag::Mark::Into,
        kit::on_edit(cx, |root, drag: &GroupDrag| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.add_group_from_panel(drag.id);
            }
        }),
    )
}

/// One encounter group in Arrivals (`group_row`): its name, which drags to the initiative list,
/// with the fight after it joins (`Fight after: Moderate`) on the heading or under it; its join
/// status and members; an initiative total and Add, which Enter in the total presses too; then
/// each fault with its repair.
fn group_row(
    run: &Run,
    group: &crate::encounter_run::RunGroup,
    focus: bool,
    block: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let id = group.id;
    let name = run.arrival_offer.label(group);
    let status = run.group_status(group, run.group_joined(group));
    let blocked = run.add_waits_words(group);
    let blank = run.group_blank_initiative(group);
    let total = run.group_totals.get(&id).cloned().unwrap_or_default();
    let small = |words: &str| super::measure::width(window, Type::Small, words);
    // A title leads with the drag glyph, drawn as its own icon before the name (`grip`): it is
    // measured as it is drawn, the icon, the gap, then the name.
    let strong = |words: &str| match words.strip_prefix(icons::DRAG) {
        Some(rest) => {
            super::measure::icon_width(window, Type::Strong, icons::DRAG)
                + theme::XS
                + super::measure::width(window, Type::Strong, rest.trim_start())
        }
        None => super::measure::width(window, Type::Strong, words),
    };
    // The fight after the group joins, by the run's kept words (`arrival_words`).
    let heading_fit = run.arrival_heading(
        group,
        f32::from(block),
        |words| f32::from(small(words)),
        |words| f32::from(strong(words)),
    );
    let split = &heading_fit.split;
    // The line's words as one, the name a test finds it by.
    let line_words = heading_fit.line.as_ref().map(|fitted| {
        let form: String = fitted
            .form
            .iter()
            .map(|(words, _)| words.as_str())
            .collect();
        match (fitted.lead.is_empty(), form.is_empty()) {
            (true, _) => form,
            (false, true) => fitted.lead.clone(),
            (false, false) => format!("{} · {form}", fitted.lead),
        }
    });
    let answer = heading_fit.line.as_ref().map(|fitted| {
        let mut words = kit::flex_row()
            .flex_wrap()
            .when(!fitted.wrap, |line| line.whitespace_nowrap());
        if !fitted.lead.is_empty() {
            let lead = if fitted.form.is_empty() {
                fitted.lead.clone()
            } else {
                format!("{} · ", fitted.lead)
            };
            words = words.child(kit::secondary_text(lead));
        }
        for (part, word) in &fitted.form {
            words = words.child(kit::text(
                Type::Small,
                if *word { c.text } else { c.muted },
                part.clone(),
            ));
        }
        words
    });
    let totals_text = heading_fit.totals.clone();
    let described = heading_fit.described.clone();
    let hover = heading_fit.hover.clone();
    let changed = view::changed_mark(group).is_some();
    let drag = (
        GroupDrag { id },
        kit::drag::Ghost::new(icons::ADD, name.clone()),
    );
    // A group whose Add waits does not drag and shows no grab: its hover and name say why.
    let hover = match &blocked {
        Some(reason) => format!("{hover}\nCannot join now: {reason}"),
        None => hover,
    };
    let grip = div()
        .id(ElementId::Name(format!("run-arrival-grip-{id}").into()))
        .flex_none()
        .w(if split.below {
            px(split.title)
        } else {
            px(split.title).min(block - px(split.room) - theme::L)
        }
        // A measured width can round below the drawn one: a whole pixel more never cuts.
        .ceil())
        .min_w_0()
        .h(Density::Read.control())
        .flex()
        .items_center()
        .gap(theme::XS)
        .child(kit::icon(
            icons::DRAG,
            Type::Strong,
            if blocked.is_some() { c.muted } else { c.text },
        ))
        .child(kit::target(
            div()
                .min_w_0()
                .ty(Type::Strong)
                .text_color(c.text)
                .truncate()
                .child(name.clone()),
            format!("Arrivals title of {name}"),
        ));
    let grip = kit::drag::source(grip, blocked.is_none().then_some(drag));
    // The handle's one name: its accessible name in the build, and the name tests find it by.
    let changed_words = if changed { ". Changed." } else { "" };
    let grip_name = match &blocked {
        Some(reason) => format!("{name} cannot join now{changed_words} {reason}"),
        None => format!("Drag {name} to the initiative list{changed_words}"),
    };
    let grip = grip.when_some(described.clone(), |grip, words| {
        grip.aria_description(words)
    });
    let grip = kit::named_target(grip.with_tooltip(hover), gpui::Role::Label, grip_name);
    let mut heading = kit::h_flex().w(block).child(grip);
    let mut below = None;
    match answer {
        Some(answer) if split.below => {
            below = Some(kit::target(answer, line_words.clone().unwrap_or_default()));
        }
        Some(answer) => {
            heading = heading.child(div().flex_1()).child(kit::target(
                div()
                    .id(ElementId::Name(format!("run-arrival-fight-{id}").into()))
                    .flex_none()
                    .child(answer)
                    .when_some(described.clone(), |line, words| line.with_tooltip(words)),
                line_words.clone().unwrap_or_default(),
            ));
        }
        None => {}
    }
    let members = match view::changed_mark(group) {
        Some(mark) => format!("{} ·\u{a0}{mark}", group.member_summary()),
        None => group.member_summary(),
    };
    let summary = if status.is_empty() {
        members
    } else {
        format!("{status} · {members}")
    };
    let add_word = view::arrival_add_word(group);
    // Enter in the total is the keyboard's Add: it adds, or says why the group waits.
    let on_enter = super::plain(cx, move |root, _, cx| {
        if let Some(run) = root.app.encounters.run_mut() {
            run.add_group_from_panel(id);
        }
        cx.notify();
    });
    let controls = kit::h_flex()
        .gap(theme::XS)
        .w(block)
        .child(div().flex_1().min_w_0().child(kit::secondary_text(summary)))
        .child(kit::secondary_text("Initiative"))
        .child(
            div()
                .id(ElementId::Name(
                    format!("run-arrival-total-box-{id}").into(),
                ))
                .key_context("RunField")
                .w(px(72.0))
                .flex_none()
                .child(
                    kit::TextField::new(
                        ElementId::Name(
                            format!("run-arrival-total-{id}-{}", blank.placeholder()).into(),
                        ),
                        total,
                    )
                    .placeholder(blank.placeholder())
                    .name(format!("Initiative total for {name}"))
                    .focus(focus)
                    .disabled(group.problem.is_some())
                    .on_change(kit::on_edit(cx, move |root, words: &str| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            run.group_totals.insert(id, words.to_owned());
                        }
                    }))
                    .on_escape(escape_arrival(cx, move |run| {
                        run.group_totals
                            .remove(&id)
                            .is_some_and(|words| !words.is_empty())
                    }))
                    .on_enter(on_enter),
                )
                .with_tooltip(blank.hint()),
        )
        .child(
            kit::Button::quiet(
                ElementId::Name(format!("run-arrival-add-{id}").into()),
                add_word,
            )
            .icon(icons::ADD)
            .name(format!("Add {name} to the initiative list"))
            .density(Density::Read)
            .blocked(blocked.clone())
            .on_click(on_run(cx, move |run| run.add_group_from_panel(id))),
        );
    let mut row = kit::v_flex()
        .gap(px(2.0))
        .py(theme::XS)
        .child(heading)
        .children(below)
        .when(heading_fit.line.is_none(), |row| {
            row.child(kit::secondary_text(totals_text.clone()))
        })
        .child(controls);
    if group.problem.is_none()
        && let Some(reason) = blocked
    {
        row = row.child(kit::text(Type::Small, c.result.warning, reason));
    }
    // The group's faults, each with its repair; `Cannot join` before them (`member_fault_row`).
    let faults = run.arrival_faults(group);
    if !faults.is_empty() {
        row = row.child(kit::secondary_text("Cannot join"));
        let on_press: kit::messages::OnPress<view::GroupRepair> =
            Rc::new(kit::messages::handler(cx, move |root, press, _, cx| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.group_repair(id, press.id);
                }
                cx.notify();
            }));
        for (at, line) in faults.into_iter().enumerate() {
            row = row.child(kit::messages::message(
                ElementId::Name(format!("run-arrival-fault-{id}-{at}").into()),
                &super::page_scope(),
                line,
                on_press.clone(),
                true,
            ));
        }
    }
    row
}

/// Escape clears just the focused field. An empty field returns to the card.
fn escape_arrival(
    cx: &mut Context<SplatRoot>,
    clear: impl Fn(&mut Run) -> bool + 'static,
) -> super::OnPlain {
    super::on_run_plain(cx, move |run| {
        if !clear(run) {
            run.close_arrivals();
        }
    })
}

/// Find or make up a creature (`add_creature_form`).
fn creature_form(
    run: &Run,
    creatures: Option<CreatureList>,
    focus: Option<ArrivalFocus>,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let mut column = kit::v_flex().gap(theme::XS);
    if let Some(picked) = run.ad_hoc.picked.clone() {
        column = column
            .child(
                kit::h_flex()
                    .child(div().flex_1().min_w_0().child(kit::text::one_line(
                        Type::Strong,
                        c.text,
                        picked.entry.name.clone(),
                    )))
                    .child(
                        kit::Button::quiet("run-creature-change", "Change")
                            .name("Choose another creature")
                            .density(Density::Read)
                            .on_click(on_run(cx, Run::change_creature)),
                    ),
            )
            .child(kit::secondary_text(picked.detail.clone()));
    } else {
        let typed_any = !run.ad_hoc.query.is_empty();
        column = column.child(kit::h_flex().gap(theme::XS).child({
            let field = kit::TextField::new("run-creature-search", run.ad_hoc.query.clone())
                .search()
                .placeholder("Find or name a creature…")
                .name("Find or name a creature")
                .trailing(div().w(kit::IconButton::SIZE).children(typed_any.then(|| {
                    kit::IconButton::new(
                        "run-creature-clear",
                        icons::CLOSE,
                        "Clear the creature search",
                    )
                    .on_click(on_run(cx, Run::change_creature))
                })))
                .focus(focus == Some(ArrivalFocus::Search))
                .on_escape(escape_arrival(cx, |run| {
                    if run.ad_hoc.query.is_empty() {
                        return false;
                    }
                    run.change_creature();
                    true
                }))
                .on_change(kit::on_edit(cx, |root, words: &str| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.ad_hoc.query = words.to_owned();
                        let typed = words.trim().to_lowercase();
                        if run.ad_hoc.show_all.as_deref() != Some(typed.as_str()) {
                            run.ad_hoc.show_all = None;
                        }
                    }
                }));
            // Up and Down in the search move over the matches (`creature_list`).
            let field = match &creatures {
                Some(creatures) => creatures.keys.field(field, cx),
                None => div().child(field),
            };
            div()
                .key_context("RunField")
                .flex_1()
                .min_w_0()
                .child(field)
        }));
        let typed = run.ad_hoc.query.trim().to_lowercase();
        let (matches, shown) = creatures
            .as_ref()
            .map_or((0, 0), |creatures| (creatures.matches, creatures.shown));
        column = column.children(creatures.and_then(|creatures| creatures.list));
        if shown < matches {
            let all = typed.clone();
            column = column.child(
                kit::Button::quiet("run-creature-show-all", format!("Show all {matches}"))
                    .density(Density::Read)
                    .hint("List every creature that matches, without more typing")
                    .on_click(on_run(cx, move |run| {
                        run.ad_hoc.show_all = Some(all.clone())
                    })),
            );
        }
        if typed.is_empty() && !run.ad_hoc.has_overrides() {
            return column.into_any_element();
        }
    }
    let add = run.creature_add();
    if add.made_up && !run.ad_hoc.query.trim().is_empty() {
        column = column.child(kit::secondary_text("Made up here. It stays in this fight."));
    }
    // A field fits its placeholder whole (`Needed`, a stat block's `11`): the words, the
    // field's frame and padding, and the caret.
    let fits = |hint: &str, least: f32| {
        (f32::from(super::measure::width(window, Type::Body, hint)) + FIELD_CHROME).max(least)
    };
    let first_label = |words: &'static str| {
        kit::secondary_text(words)
            .w(super::measure::width(window, Type::Small, "Initiative").ceil())
    };
    let first_field = fits(add.blank.placeholder(), 52.0);
    let field = |id: &'static str,
                 label: gpui::Div,
                 name: &'static str,
                 value: String,
                 hint: String,
                 width: f32,
                 focus: bool,
                 edit: fn(&mut crate::encounter_run::ad_hoc::AdHoc) -> &mut String,
                 cx: &mut Context<SplatRoot>| {
        kit::h_flex().gap(theme::XS).child(label).child(
            div().key_context("RunField").w(px(width)).child(
                kit::TextField::new(ElementId::Name(format!("{id}-{hint}").into()), value)
                    .placeholder(hint)
                    .name(name)
                    .focus(focus)
                    .on_change(kit::on_edit(cx, move |root, words: &str| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            *edit(&mut run.ad_hoc) = words.to_owned();
                        }
                    }))
                    .on_escape(escape_arrival(cx, move |run| {
                        !std::mem::take(edit(&mut run.ad_hoc)).is_empty()
                    }))
                    .on_enter(super::plain(cx, |root, _, cx| {
                        if let Some(run) = root.app.encounters.run_mut() {
                            run.add_creature_from_form();
                        }
                        cx.notify();
                    })),
            ),
        )
    };
    let form = &run.ad_hoc;
    column = column
        .child(
            kit::flex_row()
                .flex_wrap()
                .gap(theme::S)
                .child(field(
                    "run-creature-count",
                    first_label("Count"),
                    "New creature count",
                    form.count.clone(),
                    "1".into(),
                    first_field,
                    false,
                    |form| &mut form.count,
                    cx,
                ))
                .child(field(
                    "run-creature-hp",
                    kit::secondary_text("HP"),
                    "New creature HP",
                    form.hp.clone(),
                    add.hp_hint.clone(),
                    fits(&add.hp_hint, 64.0),
                    focus == Some(ArrivalFocus::Hp),
                    |form| &mut form.hp,
                    cx,
                ))
                .child(field(
                    "run-creature-ac",
                    kit::secondary_text("AC"),
                    "New creature AC",
                    form.ac.clone(),
                    add.ac_hint.clone(),
                    fits(&add.ac_hint, 52.0),
                    false,
                    |form| &mut form.ac,
                    cx,
                )),
        )
        .child(
            kit::wrapping_row()
                .gap(theme::S)
                .child(
                    field(
                        "run-creature-total",
                        first_label("Initiative"),
                        "New creature initiative total",
                        form.total.clone(),
                        add.blank.placeholder().into(),
                        first_field,
                        false,
                        |form| &mut form.total,
                        cx,
                    )
                    .id("run-creature-total-box")
                    .with_tooltip(add.blank.hint()),
                )
                .child(side_choice(run, cx)),
        )
        .child(
            div()
                .min_h(Type::Small.line_px())
                .children(add.blocked().map(kit::secondary_text)),
        )
        .child(
            kit::Button::secondary("run-creature-add", add.label.clone())
                .icon(icons::ADD)
                .fit()
                .name(format!("Add {} to the initiative list", add.name))
                .density(Density::Read)
                .blocked(add.blocked())
                .on_click(on_run(cx, |run| run.add_creature_from_form())),
        )
        .when(form.has_overrides(), |column| {
            column.child(
                kit::wrapping_row()
                    .gap(theme::S)
                    .child(kit::secondary_text(
                        "Edits carry over when you change creatures.",
                    ))
                    .child(
                        kit::Button::quiet("run-creature-reset", "Reset to defaults")
                            .density(Density::Read)
                            .on_click(on_run(cx, |run| run.ad_hoc.reset_overrides())),
                    ),
            )
        });
    column.into_any_element()
}

/// A one-line field's room around its words: the frame's padding and hairlines, the input's own
/// padding (`gpui_component` medium: 10 px a side) and the caret.
const FIELD_CHROME: f32 = 2.0 * 4.0 + 2.0 + 2.0 * 10.0 + 4.0;

/// The made-up creature's side.
fn side_choice(run: &Run, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let sides = run.sides_to_join();
    kit::h_flex()
        .gap(theme::XS)
        .child(kit::secondary_text("Side"))
        .child(
            kit::Dropdown::keyed(
                "run-creature-side",
                "Side of the new creature",
                kit::menu::side_options(sides),
                Some(run.ad_hoc.side().to_owned()),
            )
            .width(px(110.0))
            .density(Density::Read)
            .on_select(kit::on_edit(cx, move |root, side: &String| {
                if let Some(run) = root.app.encounters.run_mut()
                    && run.sides_to_join().contains(side)
                {
                    run.ad_hoc.side = Some(side.clone());
                }
            })),
        )
}
