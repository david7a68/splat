//! The Setup phase: the title, Roll NPCs
//! and Begin combat with its reason, Add to fight and Undo; each participant's row with its
//! initiative, Roll, tie moves, place, Absent and menu; the message footer; Close fight.
use super::{Side, on_command, on_run, panel, plain, roster};
use crate::encounter_run::{Command, FocusTarget, Panel, Participant, RowFocus, Run, start, view};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    div, prelude::*, px,
};
use splat_encounters_ui::encounter_settings::GroupingWords as _;
use theme::{Density, Type, TypeFace as _, colors};

/// The Setup phase.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let room = super::page_width(root, window, cx);
    let window_width = window.viewport_size().width;
    if let Some(run) = root.app.encounters.run_mut() {
        run.refresh_roster_faults();
        if run.page.focus == Some(FocusTarget::FirstMissing)
            && !run.page.lookup_open()
            && let Some(index) = run
                .state()
                .participants
                .iter()
                .position(|p| p.initiative.is_none() && p.present)
        {
            run.focus_row(index, RowFocus::SetupTotal);
        }
    }
    // Keep room for a full roster and a card before adding a second reading pane.
    let card = super::panel_width(Side::Live, room, window_width);
    let spare = room - px(theme::RUN_LARGE.max_width) - card - theme::M * 2.0;
    let reading = (spare >= theme::PANEL_MIN_WIDTH).then(|| spare.min(theme::PANEL_MAX_WIDTH));
    let room = room - reading.map_or(px(0.0), |width| width + theme::M);
    if let Some(run) = root.app.encounters.run_mut() {
        run.page
            .show_reading_column(reading.is_some() && !run.page.hide_panel());
    }
    let side = super::side_width(Side::Setup, room, window_width, cx);
    let arrivals = super::arrivals_prepare(root);
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    if run.page.focus == Some(FocusTarget::Begin)
        && let Some(handle) = &root.pages.run.begin_focus
    {
        window.focus(handle, cx);
    }
    let width = if run.page.hide_panel() {
        (room - theme::M).min(px(theme::RUN_LARGE.max_width))
    } else {
        room - side - theme::M
    };
    // The room a menu of this column keeps inside: the column, clear of the rows' scroll
    // bar lane and of the panel's splitter (`kit::layer`).
    let main = kit::v_flex()
        .relative()
        .h_full()
        .w(width)
        .flex_none()
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(header(
            run,
            root.pages.run.begin_focus.as_ref(),
            width,
            window,
            cx,
        ))
        .child(kit::rule())
        .children(roster_faults(run))
        .child(
            kit::v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    panel::group_drop_zone(kit::v_flex().flex_1().min_h_0(), "run-setup-drop", cx)
                        .child(kit::scroll_column(
                            "run-setup-rows",
                            rows(run, width >= px(theme::RUN_LARGE.max_width), cx),
                        )),
                )
                .children(kit::panes::message_footer(
                    "run-setup-rows",
                    super::footer::messages(run, true, cx),
                )),
        )
        .child(kit::layer::room_end());
    let mut page = kit::flex_row().size_full().child(main);
    if !run.page.hide_panel() {
        let card = match run.page.panel() {
            Panel::Log | Panel::Encounter if run.page.reading_column() => Panel::Reference,
            panel => panel,
        };
        let panel = panel::render(root, run, card, side, arrivals, window, cx);
        page = page.child(div().w(theme::M).flex_none()).child(
            super::side_column(Side::Setup, room, window_width).render(room, panel, window, cx),
        );
        if let Some(width) = reading {
            page = page
                .child(div().w(theme::M).flex_none())
                .child(panel::reading_column(
                    root,
                    run,
                    width,
                    window.viewport_size().height,
                    cx,
                ));
        }
    }
    page.into_any_element()
}

/// Reserve space under readiness for tied names so the fields stay in place.
fn header(
    run: &Run,
    begin_focus: Option<&gpui::FocusHandle>,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let blocked = run.setup_blocked();
    let default_roll = run.initiative().grouping;
    let tied = run.tied_rows();
    let title =
        kit::v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::text::one_line(Type::Title, c.text, "Setup"));
    let ties = (!tied.is_empty()).then(|| {
        let rows = &run.state().participants;
        let count = format!("{} tied", tied.len());
        let mut order = count.clone();
        let mut last = None;
        for i in tied {
            let row = &rows[i];
            order.push_str(if last == row.initiative {
                " → "
            } else {
                " · "
            });
            order.push_str(&row.shown_name());
            last = row.initiative;
        }
        kit::target(
            kit::text::one_line(Type::Small, c.muted, order.clone()),
            count,
        )
        .id("run-setup-ties")
        .with_tooltip(order)
    });
    let mut modes = kit::MenuButton::new(
        "run-roll-npcs-menu",
        kit::Button::secondary("run-roll-npcs-more", "")
            .icon(icons::DOWN)
            .name("Roll NPC initiative another way")
            .density(Density::Glance),
    )
    .heading("This roll only");
    for mode in run.roll_choices() {
        modes = modes.item(
            kit::MenuItem::new(mode.label())
                .checked(mode == default_roll)
                .on_click(roll_npcs(cx, mode)),
        );
    }
    let roll = kit::flex_row()
        .gap(px(2.0))
        .child(
            kit::Button::secondary("run-roll-npcs", "Roll NPCs")
                .name("Roll NPC initiative")
                .icon(icons::DICE)
                .density(Density::Glance)
                .key("Ctrl+R")
                .hint(format!("Campaign default: {}", default_roll.label()))
                .on_click(roll_npcs(cx, default_roll)),
        )
        .child(modes);
    let begin = kit::v_flex().items_end().child(
        kit::Button::primary("run-begin-combat", "Start round 1")
            .density(Density::Glance)
            .when_some(begin_focus, |button, handle| button.focus_handle(handle))
            .blocked(blocked.clone())
            .on_click(
                cx.listener(|root: &mut SplatRoot, event: &gpui::ClickEvent, _, cx| {
                    if let Some(run) = root.app.encounters.run_mut() {
                        run.page.started_by_click = matches!(event, gpui::ClickEvent::Mouse(_));
                        run.page.show(Panel::Reference);
                        run.run_command(Command::Begin);
                    }
                    cx.notify();
                }),
            ),
    );
    let first = kit::flex_row()
        .items_start()
        .gap(theme::S)
        .child(title)
        .child(roll)
        .child(begin);
    // Why Begin combat waits, or who goes first, on the line under the header: it wraps there
    // and never pushes the button into the side panel.
    let ready = if let Some(reason) = blocked.clone() {
        kit::flex_row()
            .justify_end()
            .child(kit::secondary_text(reason).min_w_0())
            .into_any_element()
    } else {
        let first = run
            .state()
            .order
            .iter()
            .copied()
            .find(|i| run.state().participants[*i].present);
        let words = first.map_or_else(
            || "Everyone is ready".to_owned(),
            |i| {
                format!(
                    "Everyone is ready · {} goes first",
                    run.state().participants[i].shown_name()
                )
            },
        );
        // The status's mark, then its words as kit text, which records them where they are
        // drawn (`Shell::texts`).
        kit::flex_row()
            .justify_end()
            .items_start()
            .gap(theme::XS)
            .child(kit::icon(icons::OK, Type::Small, c.muted).flex_none())
            .child(kit::secondary_text(words).min_w_0())
            .into_any_element()
    };
    let ready = kit::v_flex()
        .min_h(Type::Small.line_px() * 2.)
        .child(ready)
        .children(ties);
    // Use the same fitted labels as the live header. Move both history
    // buttons to the next line when the actions leave too little room.
    let close = super::footer::close_button(run, cx);
    let add = super::header::add_to_fight(run, true, cx);
    let add = if width >= px(theme::RUN_COMPACT.max_width) {
        add.key("Ctrl+G")
    } else {
        add
    };
    let sync = super::footer::sync_party(run, cx);
    let action_width = |button: &kit::Button| button.width(window).ceil() + theme::XS;
    let actions = close.leading_width(window).ceil()
        + theme::XS
        + action_width(&add)
        + sync.as_ref().map_or(px(0.), action_width);
    let redo = super::header::redo_width(window);
    let minimum = super::header::empty_undo_min_width(run, window) + redo;
    let room = if width - actions >= minimum {
        width - actions
    } else {
        width
    };
    let undo = kit::h_flex()
        .flex_1()
        .min_w(room)
        .justify_end()
        .child(super::header::undo(run, room - redo, window, cx));
    kit::v_flex()
        .flex_none()
        .gap(theme::XS)
        .pb(theme::XS)
        .child(super::header::path(run, None, cx))
        .child(first)
        .child(ready)
        .child(
            kit::button::toolbar(close)
                .flex_wrap()
                .gap(theme::XS)
                .child(add)
                .children(sync)
                .child(undo),
        )
        .children(super::header::setup_sync(run, width, window, cx))
        .children(run.close_reason().map(kit::secondary_text))
}

/// Roll NPCs in a way: the step, then the keyboard goes to the first missing initiative.
fn roll_npcs(
    cx: &mut Context<SplatRoot>,
    mode: splat_encounters_ui::encounter_settings::Grouping,
) -> super::OnClick {
    on_run(cx, move |run| run.roll_npcs(mode))
}

/// Each unread roster row's fault, with the file's line (`roster_faults`).
fn roster_faults(run: &Run) -> Vec<AnyElement> {
    super::super::encounters::unread_rows(
        "run-setup",
        &run.roster_faults,
        run.roster_source.as_ref(),
    )
}

/// The rows, under their `INITIATIVE` label.
fn rows(run: &Run, wide: bool, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let c = colors();
    // Two tie arrows and the menu each take one square icon button.
    let buttons = kit::IconButton::SIZE * 3.0;
    let slots = roster::INITIATIVE_FIELD + buttons + place_width(run) + HERE;
    let mut column = kit::v_flex().w_full().child(
        kit::flex_row()
            .h(px(28.0))
            .items_end()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(wide, |name| name.max_w(roster::NAME_LIMIT))
                    .pl(theme::S)
                    .overflow_hidden()
                    .child(kit::label("PARTICIPANTS", run.state().participants.len())),
            )
            .when(wide, |line| {
                line.child(stats(None))
                    .child(div().w(ROLL_WIDTH).flex_none())
            })
            .child(
                div()
                    .w(slots)
                    .flex_none()
                    .child(kit::text(Type::Label, c.muted, "INITIATIVE")),
            ),
    );
    // Each row's place in the order, worked out once for the list (`None` until every present
    // row has an initiative): a row never scans the roster, so a frame grows with the roster,
    // not with its square.
    let everyone_set = run
        .state()
        .participants
        .iter()
        .enumerate()
        .all(|(index, p)| {
            !p.present
                || (p.initiative.is_some()
                    && !run
                        .setup_inputs
                        .get(&index)
                        .is_some_and(|value| Run::invalid_total(value)))
        });
    let mut places = vec![None; run.state().participants.len()];
    let mut active = 0;
    let mut shared = std::collections::HashMap::new();
    for (place, &index) in run.state().order.iter().enumerate() {
        let row = &run.state().participants[index];
        if row.present {
            active += 1;
            places[index] = Some((place, active));
            if let Some(key) = row.shared_roll.as_deref() {
                *shared.entry(key).or_insert(0) += 1;
            }
        }
    }
    for (index, &place) in places.iter().enumerate() {
        let shared_roll = run.state().participants[index]
            .shared_roll
            .as_deref()
            .and_then(|key| shared.get(key))
            .is_some_and(|&count| count > 1);
        let rank = place.filter(|_| everyone_set).map(|(_, rank)| rank);
        column = column.child(row(
            run,
            index,
            place.map(|(place, _)| place),
            rank,
            shared_roll,
            wide,
            cx,
        ));
    }
    column
}

const ROLL_WIDTH: gpui::Pixels = px(64.0);

/// Keep the same columns as combat where there is room. The headings
/// and the cells share one layout, even for a PC without a Roll button.
fn stats(row: Option<&Participant>) -> gpui::Div {
    let c = colors();
    let number = |name: &'static str, value: Option<i64>| {
        let text = if row.is_some() {
            kit::text(
                Type::Numeral,
                c.muted,
                value.map_or_else(|| "—".to_owned(), |n| n.to_string()),
            )
        } else {
            kit::text(Type::Label, c.muted, name)
        };
        div().w(theme::L * 2.5).flex_none().child(text)
    };
    kit::h_flex()
        .flex_none()
        .child(number("AC", row.and_then(|p| p.armor_class)))
        .child(if let Some(p) = row {
            number("PP", roster::perception(p)).into_any_element()
        } else {
            number("PP", None)
                .id("run-setup-pp")
                .with_tooltip("Passive Perception")
                .into_any_element()
        })
        .child(div().w(theme::L * 8.5).flex_none().child(match row {
            Some(p) => roster::life(p, theme::RUN_COMPACT, false),
            None => kit::text(Type::Label, c.muted, "HP"),
        }))
}

/// The Here checkbox keeps the same width in both states.
const HERE: gpui::Pixels = px(88.0);

/// Reserve the widest possible ordinal before anyone rolls, even with absent rows.
fn place_width(run: &Run) -> gpui::Pixels {
    if run.state().participants.len() < 100 {
        theme::XL + theme::XS
    } else {
        theme::XL + theme::M
    }
}

/// A row's key for Shift+F10 while the keyboard is inside it.
pub(super) const ROW_KEY: &str = "RunSetupRow";

/// The Setup menu of the row with this key: its button and Shift+F10 (`keys`) open it.
pub(super) fn row_menu_id(key: &str) -> ElementId {
    ElementId::Name(format!("run-setup-menu-{key}").into())
}

/// Selecting a name or its details replaces fight notes with the participant's card.
/// Keep the correction tools open while the DM works down the list.
fn select(run: &mut Run, index: usize) {
    run.page.select_setup(index);
}

/// One participant's row in setup; `place` is its place in the order once every present row
/// has an initiative.
fn row(
    run: &Run,
    index: usize,
    place: Option<usize>,
    rank: Option<usize>,
    shared_roll: bool,
    wide: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.state().participants[index];
    let selected = run.page.selected() == index
        && (matches!(
            run.page.panel(),
            Panel::Reference | Panel::Conditions | Panel::Record
        ) || (run.page.reading_column() && run.page.panel() != Panel::Groups));
    let mut detail = detail_line(run, p, wide);
    if shared_roll && p.present {
        detail.push(("Shared roll".to_owned(), colors().muted));
    }
    let name = p.name.clone();
    let row_name = format!(
        "{name} · {}",
        detail
            .iter()
            .map(|(words, _)| words.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    );
    // The name shares its line with the controls, and the detail line runs under the whole row, so
    // a narrow roster gives the name the room and nothing overlaps (`setup_row`).
    let label_id = ElementId::Name(format!("run-setup-row-{}", p.key).into());
    let label = div()
        .id(label_id.clone())
        .role(gpui::Role::Button)
        .aria_label(row_name.clone())
        .aria_selected(selected)
        .flex()
        .flex_col()
        .justify_center()
        .flex_1()
        .min_w_0()
        .when(wide, |name| name.max_w(roster::NAME_LIMIT))
        .min_h(Density::Scan.control())
        .pl(theme::S)
        // In a narrow NPC row the Roll button already supplies the gap.
        .when(wide || !p.npc, |label| label.pr(theme::S))
        .cursor_pointer()
        .child(kit::body_text(name.clone()).text_size(Type::Name.size_px()))
        .on_click(on_run(cx, move |run| select(run, index)));
    let detail = div()
        .id(ElementId::Name(
            format!("run-setup-detail-{}", p.key).into(),
        ))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(theme::XS)
        .px(theme::S)
        .pb(theme::XS)
        .cursor_pointer()
        // The parts with ` · ` between them (`Absent · Party · HP …`).
        .children(
            detail
                .into_iter()
                .enumerate()
                .flat_map(|(at, (words, color))| {
                    let dot = (at > 0).then(|| kit::secondary_text("·"));
                    dot.into_iter()
                        .chain(std::iter::once(kit::text(Type::Small, color, words)))
                }),
        )
        .on_click(on_run(cx, move |run| select(run, index)));
    let label = kit::target(kit::target(label, row_name), name.clone());
    let label = kit::focus::stop(label, label_id, None, kit::focus::Ring::Border);
    let detail = kit::target(detail, format!("Detail of {name}"));
    // Party rows give up their Roll slot to the name (`setup_slots`).
    let roll = p.npc.then(|| {
        div().w(ROLL_WIDTH).flex_none().child(
            kit::Button::quiet(
                ElementId::Name(format!("run-setup-roll-{}", p.key).into()),
                "Roll",
            )
            .icon(icons::DICE)
            .density(Density::Scan)
            .name(format!("Roll for {name}"))
            .blocked(
                p.initiative_bonus
                    .is_none()
                    .then_some("Set an initiative bonus, or type a total."),
            )
            .on_click(on_command(cx, Command::RollInitiative(index))),
        )
    });
    let initiative = initiative_field(run, index, cx);
    let tie = div()
        .w(kit::IconButton::SIZE * 2.0)
        .flex_none()
        .flex()
        .flex_row()
        .children(tie_controls(run, index, place, cx));
    let place = rank.map(view::ordinal).unwrap_or_default();
    let present = p.present;
    let absent = kit::Checkbox::new(
        ElementId::Name(format!("run-setup-absent-{}", p.key).into()),
        "Here",
        present,
    )
    .name(format!("Here: {name}"))
    .on_click(on_command(cx, Command::Presence(index, !present)));
    let mut menu = kit::MenuButton::icon(
        row_menu_id(&p.key),
        kit::IconButton::more(
            ElementId::Name(format!("run-setup-more-{}", p.key).into()),
            &name,
        )
        .row_shortcut(),
    )
    .item(
        kit::MenuItem::new("Correct").on_click(on_run(cx, move |run| {
            run.page.correct(index);
        })),
    )
    // A heal before combat (a short rest): Correct, with the keyboard in its `Heal` field.
    .item(kit::MenuItem::new("Heal").on_click(on_run(cx, move |run| {
        run.page.correct(index);
        run.focus_row(index, RowFocus::Heal);
    })))
    // A short tag that matches a miniature: Correct, with the keyboard in its `Tag` field.
    .item(kit::MenuItem::new("Tag").on_click(on_run(cx, move |run| {
        run.page.correct(index);
        run.focus_row(index, RowFocus::Tag);
    })));
    // How this creature's group starts: its initiative and its HP, for every row of it.
    if p.npc {
        let bonus = p.initiative_bonus;
        let score = bonus.map(start::score);
        let dice = start::hp_dice(p);
        let choices = [
            (
                start::InitiativeBy::Roll,
                "Roll initiative".to_owned(),
                start::creature_initiative_refusal(run.state(), index),
            ),
            (
                start::InitiativeBy::Score,
                score.map_or_else(
                    || "Initiative score".to_owned(),
                    |score| format!("Initiative score ({score})"),
                ),
                start::creature_initiative_refusal(run.state(), index),
            ),
        ];
        for (at, (by, words, blocked)) in choices.into_iter().enumerate() {
            let item = kit::MenuItem::new(words)
                .checked(p.initiative_by == by)
                .blocked(blocked)
                .on_click(on_command(cx, Command::InitiativeBy(index, by)));
            menu = menu.item(if at == 0 {
                item.heading_before("Every row of this creature")
            } else {
                item
            });
        }
        let average = start::average_hp(p);
        for (by, words) in [
            (
                start::HpBy::Average,
                average.map_or_else(
                    || "Average HP".to_owned(),
                    |hp| format!("Average HP ({hp})"),
                ),
            ),
            (
                start::HpBy::Rolled,
                dice.as_ref().map_or_else(
                    || "Rolled HP".to_owned(),
                    |dice| format!("Rolled HP ({dice})"),
                ),
            ),
        ] {
            menu = menu.item(
                kit::MenuItem::new(words)
                    .checked(p.hp_by == by)
                    .blocked(run.hp_choice_refusal(index, by))
                    .on_click(on_command(cx, Command::HpBy(index, by))),
            );
        }
    }
    let npc = p.npc;
    menu = menu.item(
        kit::MenuItem::new("NPC")
            .rule_before()
            .checked(npc)
            .on_click(on_command(cx, Command::Npc(index, !npc))),
    );
    for mode in [-1_i8, 0, 1] {
        let item = kit::MenuItem::new(crate::encounter_run::mode_label(mode))
            .checked(mode == p.initiative_mode)
            .on_click(on_command(cx, Command::RollMode(index, mode)));
        menu = menu.item(if mode == -1 {
            item.heading_before("Initiative roll")
        } else {
            item
        });
    }
    let line = kit::h_flex()
        .w_full()
        .pt(theme::XS)
        .child(label)
        .when(wide, |line| line.child(stats(Some(p))))
        .when(wide && !p.npc, |line| {
            line.child(div().w(ROLL_WIDTH).flex_none())
        })
        .children(roll)
        .child(initiative)
        .child(tie)
        .child(kit::target(
            div()
                .w(place_width(run))
                .flex_none()
                .child(kit::secondary_text(place.clone())),
            format!("Place of {name}: {place}"),
        ))
        .child(div().w(HERE).flex_none().child(absent))
        .child(
            div()
                .relative()
                .child(kit::layer::body_height_start(theme::M))
                .child(menu)
                .child(kit::layer::room_end()),
        );
    let mut context = gpui::KeyContext::default();
    context.set(ROW_KEY, p.key.clone());
    let opener = row_menu_id(&p.key);
    kit::v_flex()
        .key_context(context)
        .w_full()
        .pb(theme::HAIRLINE_WIDTH)
        .relative()
        .when(selected, kit::selected_look)
        .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
            kit::menu::open_popup(opener.clone(), window, cx);
            cx.stop_propagation();
        })
        .child(line)
        .child(detail)
        .into_any_element()
}

/// The detail under a setup row's name: side, HP, temp HP, AC, HP state, conditions; a line
/// that could not be read and Absent first.
fn detail_line(run: &Run, p: &Participant, wide: bool) -> Vec<(String, gpui::Hsla)> {
    let c = colors();
    let display = |value: Option<i64>| value.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let mut parts = Vec::new();
    if let Some(line) = run.roster_fault_line(p.row_key()) {
        parts.push((format!("Line {line} not read"), c.result.error));
    }
    if !p.present {
        parts.push(("Absent".to_owned(), c.muted));
    }
    if !p.tag.is_empty() {
        parts.push((format!("Tag: {}", p.tag), c.text));
    }
    let mut numbers = crate::design::reader::human_label(&p.side);
    if !wide {
        let hp = splat_party::combat_sync::fraction(display(p.hp()), display(p.max_hp));
        numbers.push_str(&format!(" · HP {hp}"));
        if p.temporary_hp > 0 {
            numbers.push_str(&format!(" +{} temp", p.temporary_hp));
        }
        numbers.push_str(&format!(" · AC {}", display(p.armor_class)));
    }
    parts.push((numbers, c.muted));
    if let Some((_, word, color)) = crate::design::hp_word(p.hp(), p.max_hp) {
        parts.push((word.to_owned(), crate::gui::theme::color(color)));
    }
    if p.stat_changes() {
        parts.push(("Changed".to_owned(), c.participant.changed));
    }
    if p.npc_identity() {
        parts.push((format!("as {}", p.definition.name), c.muted));
    }
    if p.initiative_by == start::InitiativeBy::Score {
        parts.push(("Initiative score".to_owned(), c.muted));
    }
    if p.hp_by == start::HpBy::Rolled {
        parts.push(("Rolled HP".to_owned(), c.muted));
    }
    for condition in &p.conditions {
        parts.push((condition.words(), c.muted));
    }
    parts
}

/// The initiative field: a typed total is a step; Enter goes on to the next missing one.
fn initiative_field(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> AnyElement {
    let p = &run.state().participants[index];
    let typed = run.setup_inputs.get(&index).cloned();
    let value = match typed {
        Some(text)
            if Run::invalid_total(&text) || crate::design::parse_signed(&text) == p.initiative =>
        {
            text
        }
        _ => p.initiative.map_or_else(String::new, |n| n.to_string()),
    };
    let focus = run.page.wants_row(&p.key, RowFocus::SetupTotal);
    div()
        .key_context("RunField")
        .w(super::roster::INITIATIVE_FIELD)
        .flex_none()
        .child(
            kit::TextField::new(
                ElementId::Name(format!("run-setup-initiative-{}", p.key).into()),
                value,
            )
            .name(format!("Initiative for {}", p.name))
            .tight()
            .focus(focus)
            .on_change(kit::on_edit(cx, move |root, words: &str| {
                if let Some(run) = root.app.encounters.run_mut() {
                    let text = words.to_owned();
                    let parsed = crate::design::parse_signed(&text);
                    run.setup_inputs.insert(index, text);
                    if !Run::invalid_total(words)
                        && parsed != run.state().participants[index].initiative
                    {
                        run.run_command(Command::Initiative(index, parsed));
                    }
                }
            }))
            .on_enter(plain(cx, move |root, _, cx| {
                if let Some(run) = root.app.encounters.run_mut()
                    && !run
                        .setup_inputs
                        .get(&index)
                        .is_some_and(|value| Run::invalid_total(value))
                {
                    run.initiative_entered(index);
                }
                cx.notify();
            })),
        )
        .into_any_element()
}

/// Move a tied row before or after the one it ties with (`setup_tie_controls`).
fn tie_controls(
    run: &Run,
    index: usize,
    place: Option<usize>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let Some((position, up, down)) =
        place.and_then(|place| run.setup_tie_directions_at(index, place))
    else {
        return Vec::new();
    };
    let p = &run.state().participants[index];
    let mut controls = Vec::new();
    for (destination, icon, relation) in [
        (up, icons::MOVE_UP, "before"),
        (down, icons::MOVE_DOWN, "after"),
    ] {
        if let Some(destination) = destination {
            let name = format!(
                "Move {} {relation} {}",
                p.name,
                run.state().participants[run.state().order[destination]].name
            );
            controls.push(
                kit::IconButton::new(
                    ElementId::Name(format!("run-tie-{relation}-{}", p.key).into()),
                    icon,
                    name,
                )
                .on_click(on_command(cx, Command::Move(position, destination)))
                .into_any_element(),
            );
        } else {
            controls.push(
                div()
                    .size(kit::IconButton::SIZE)
                    .flex_none()
                    .into_any_element(),
            );
        }
    }
    controls
}
