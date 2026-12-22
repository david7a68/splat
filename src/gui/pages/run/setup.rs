//! Setup: each participant's initiative and presence, then round 1.
use super::{
    Side, arrivals, header, on_command, on_run, on_run_plain, on_value, roster, run_field,
};
use crate::encounter_run::{Command, FocusTarget, Panel, Participant, RowFocus, Run, start, view};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};
use splat_encounters_ui::encounter_settings::{Grouping, GroupingWords as _};
use theme::{Density, Type, TypeFace as _, colors};

const ROLL: Pixels = px(64.0);
const HERE: Pixels = px(88.0);
const PLACE: Pixels = px(40.0);

/// A row's key for Shift+F10 while the keyboard is inside it.
pub(super) const ROW_KEY: &str = "RunSetupRow";

pub(super) fn row_menu_id(key: &str) -> ElementId {
    ElementId::Name(format!("run-setup-menu-{key}").into())
}

pub(super) fn render(
    root: &mut SplatRoot,
    room: Pixels,
    reading: Option<Pixels>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if let Some(run) = root.app.encounters.run_mut() {
        run.refresh_roster_faults();
        let mut people = run.state().participants.iter();
        if run.page.focus == Some(FocusTarget::FirstMissing)
            && !run.page.lookup_open
            && let Some(index) = people.position(|p| p.initiative.is_none() && p.present)
        {
            run.focus_row(index, RowFocus::SetupTotal);
        }
    }
    let Some(run) = root.app.encounters.run() else {
        return div().into_any_element();
    };
    let begin = root.pages.run.begin_focus.as_ref();
    if run.page.focus == Some(FocusTarget::Begin)
        && let Some(handle) = begin
    {
        window.focus(handle, cx);
    }
    let width = super::list_width(run, Side::Setup, room, window, cx);
    let faults = super::super::encounters::unread_rows(
        "run-setup",
        &run.roster_faults,
        run.roster_source.as_ref(),
    );
    let rows = rows(run, width >= px(theme::RUN_LARGE.max_width), cx);
    let list = kit::v_flex().flex_1().min_h_0();
    let list = arrivals::drop_zone(list, "run-setup-drop", cx)
        .child(kit::scroll_column("run-setup-rows", rows));
    let notes = super::footer::notes("run-messages", run.notes(), cx);
    let main = kit::v_flex()
        .relative()
        .h_full()
        .w(width)
        .flex_none()
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(top(run, begin, width, window, cx))
        .child(kit::rule())
        .children(faults)
        .child(list)
        .children(kit::panes::message_footer("run-setup-rows", notes))
        .child(kit::layer::room_end());
    super::with_panel(root, Side::Setup, main, (room, reading), window, cx)
}

fn top(
    run: &Run,
    begin_focus: Option<&gpui::FocusHandle>,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let blocked = run.setup_blocked();
    let grouping = run.initiative().grouping;
    let roll = |cx: &Context<SplatRoot>, mode: Grouping| on_run(cx, move |run| run.roll_npcs(mode));
    let more = kit::Button::secondary("run-roll-npcs-more", "")
        .icon(icons::DOWN)
        .name("Roll NPC initiative another way")
        .density(Density::Glance);
    let mut modes = kit::MenuButton::new("run-roll-npcs-menu", more).heading("This roll only");
    for mode in run.roll_choices() {
        let item = kit::MenuItem::new(mode.label()).checked(mode == grouping);
        modes = modes.item(item.on_click(roll(cx, mode)));
    }
    let roll = kit::Button::secondary("run-roll-npcs", "Roll NPCs")
        .name("Roll NPC initiative")
        .icon(icons::DICE)
        .density(Density::Glance)
        .key("Ctrl+R")
        .hint(format!("Campaign default: {}", grouping.label()))
        .on_click(roll(cx, grouping));
    let begin = kit::Button::primary("run-begin-combat", "Start round 1")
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
        );
    let title = kit::text::one_line(Type::Title, c.text, "Setup");
    let first = kit::flex_row()
        .items_start()
        .gap(theme::S)
        .child(title.flex_1().min_w_0())
        .child(kit::flex_row().gap(px(2.0)).child(roll).child(modes))
        .child(begin);

    let ready = blocked.is_none();
    let words = blocked.unwrap_or_else(|| {
        let people = &run.state().participants;
        let mut order = run.state().order.iter().map(|index| &people[*index]);
        match order.find(|p| p.present) {
            Some(p) => format!("Everyone is ready · {} goes first", p.shown_name()),
            None => "Everyone is ready".to_owned(),
        }
    });
    let ready = kit::flex_row()
        .justify_end()
        .items_start()
        .gap(theme::XS)
        .when(ready, |line| {
            line.child(kit::icon(icons::OK, Type::Small, c.muted).flex_none())
        })
        .child(kit::secondary_text(words).min_w_0());
    let add = header::add_to_fight(run, cx);
    let add = if width >= px(theme::RUN_COMPACT.max_width) {
        add.key("Ctrl+G")
    } else {
        add
    };
    let actions = kit::button::toolbar(super::footer::close_button(run, cx))
        .flex_wrap()
        .gap(theme::XS)
        .child(add)
        .children(super::footer::sync_party(run, cx))
        .child(header::history(run, Density::Read, cx).flex_1());
    let close = run.close_reason().map(kit::secondary_text);
    kit::v_flex()
        .flex_none()
        .gap(theme::XS)
        .pb(theme::XS)
        .child(header::path(run, None, cx))
        .child(first)
        // Room for the ties, so the fields below stay in place.
        .child(
            kit::v_flex()
                .min_h(Type::Small.line_px() * 2.)
                .child(ready)
                .children(ties(run)),
        )
        .child(actions)
        .children(header::sync_alert(run, width, window, cx))
        .children(close)
}

/// The tied rows in their order: an arrow between two of one total.
fn ties(run: &Run) -> Option<AnyElement> {
    let tied = run.tied_rows();
    if tied.is_empty() {
        return None;
    }
    let count = format!("{} tied", tied.len());
    let mut order = count.clone();
    let mut last = None;
    for index in tied {
        let row = &run.state().participants[index];
        let same = last == row.initiative;
        order.push_str(if same { " → " } else { " · " });
        order.push_str(&row.shown_name());
        last = row.initiative;
    }
    let words = kit::text::one_line(Type::Small, colors().muted, order.clone());
    let words = super::cut("run-setup-ties", words, order);
    Some(kit::target(words, count).into_any_element())
}

fn rows(run: &Run, wide: bool, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let people = &run.state().participants;
    let slots = roster::INITIATIVE_FIELD + kit::IconButton::SIZE * 3.0 + PLACE + HERE;
    let name = div()
        .flex_1()
        .min_w_0()
        .when(wide, |name| name.max_w(roster::NAME_LIMIT))
        .pl(theme::S)
        .overflow_hidden()
        .child(kit::label("PARTICIPANTS", people.len()));
    let initiative = kit::text(Type::Label, colors().muted, "INITIATIVE");
    let labels = kit::flex_row()
        .h(px(28.0))
        .items_end()
        .child(name)
        .when(wide, |line| {
            line.child(stats(None)).child(div().w(ROLL).flex_none())
        })
        .child(div().w(slots).flex_none().child(initiative));
    // The places show only when every present row has its total.
    let bad = |index| {
        run.setup_inputs
            .get(&index)
            .is_some_and(|words| Run::invalid_total(words))
    };
    let everyone_set = (0..people.len())
        .all(|index| !people[index].present || (people[index].initiative.is_some() && !bad(index)));
    let mut rank = 0;
    let mut places = vec![(None, None); people.len()];
    let mut shared = std::collections::HashMap::<&str, usize>::new();
    for (place, &index) in run.state().order.iter().enumerate() {
        if people[index].present {
            rank += 1;
            places[index] = (Some(place), everyone_set.then_some(rank));
            if let Some(key) = &people[index].shared_roll {
                *shared.entry(key).or_default() += 1;
            }
        }
    }
    let mut column = kit::v_flex().w_full().child(labels);
    for (index, place) in places.into_iter().enumerate() {
        let key = people[index].shared_roll.as_deref();
        let together = key
            .and_then(|key| shared.get(key))
            .is_some_and(|count| *count > 1);
        column = column.child(row(run, index, place, together, wide, cx));
    }
    column
}

/// AC, passive Perception and HP, as in the fight, or their labels.
fn stats(row: Option<&Participant>) -> gpui::Div {
    let c = colors();
    let number = |name: &'static str, value: Option<i64>| {
        let shown = value.map_or_else(|| "—".to_owned(), |n| n.to_string());
        let text = match row {
            Some(_) => kit::text(Type::Numeral, c.muted, shown),
            None => kit::text(Type::Label, c.muted, name),
        };
        div().w(theme::L * 2.5).flex_none().child(text)
    };
    let perception = number("PP", row.and_then(roster::perception));
    let perception = match row {
        Some(_) => perception.into_any_element(),
        None => perception
            .id("run-setup-pp")
            .with_tooltip("Passive Perception")
            .into_any_element(),
    };
    let life = match row {
        Some(p) => roster::life(p, theme::RUN_COMPACT, false),
        None => kit::text(Type::Label, c.muted, "HP"),
    };
    kit::h_flex()
        .flex_none()
        .child(number("AC", row.and_then(|p| p.armor_class)))
        .child(perception)
        .child(div().w(theme::L * 8.5).flex_none().child(life))
}

fn row(
    run: &Run,
    index: usize,
    (place, rank): (Option<usize>, Option<usize>),
    shared_roll: bool,
    wide: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.state().participants[index];
    let id = |part: &str| ElementId::Name(format!("run-setup-{part}-{}", p.key).into());
    let card = matches!(
        run.page.panel,
        Panel::Reference | Panel::Conditions | Panel::Record
    );
    let card = card || (run.page.reading_column && run.page.panel != Panel::Groups);
    let selected = run.page.selected == index && card;
    let mut detail = detail(run, p, wide);
    if shared_roll && p.present {
        detail.push(("Shared roll".to_owned(), colors().muted));
    }
    let name = p.name.clone();
    let facts: Vec<_> = detail.iter().map(|(words, _)| words.as_str()).collect();
    let row_name = format!("{name} · {}", facts.join(" · "));
    let select = |cx: &Context<SplatRoot>| on_run(cx, move |run| run.page.select_setup(index));
    let label = div()
        .id(id("row"))
        .role(gpui::Role::Button)
        .aria_label(row_name.clone())
        .aria_selected(selected)
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .when(wide, |name| name.max_w(roster::NAME_LIMIT))
        .min_h(Density::Scan.control())
        .px(theme::S)
        .cursor_pointer()
        .child(kit::body_text(name.clone()).text_size(Type::Name.size_px()))
        .on_click(select(cx));
    let label = kit::target(kit::target(label, row_name), name.clone());
    let label = kit::focus::stop(label, id("row"), None, kit::focus::Ring::Border);
    let mut line = kit::flex_row().flex_wrap().items_center().gap_x(theme::XS);
    for (at, (words, color)) in detail.into_iter().enumerate() {
        line = line
            .when(at > 0, |line| line.child(kit::secondary_text("·")))
            .child(kit::text(Type::Small, color, words));
    }
    let detail = line
        .id(id("detail"))
        .px(theme::S)
        .pb(theme::XS)
        .cursor_pointer()
        .on_click(select(cx));
    let detail = kit::target(detail, format!("Detail of {name}"));
    let roll = p.npc.then(|| {
        let missing = p.initiative_bonus.is_none();
        kit::Button::quiet(id("roll"), "Roll")
            .icon(icons::DICE)
            .density(Density::Scan)
            .name(format!("Roll for {name}"))
            .blocked(missing.then_some("Set an initiative bonus, or type a total."))
            .on_click(on_command(cx, Command::RollInitiative(index)))
    });
    let slot = |width: Pixels| div().w(width).flex_none();
    let present = p.present;
    let here = kit::Checkbox::new(id("absent"), "Here", present)
        .name(format!("Here: {name}"))
        .on_click(on_command(cx, Command::Presence(index, !present)));
    let place_words = rank.map(view::ordinal).unwrap_or_default();
    let place_name = format!("Place of {name}: {place_words}");
    let line = kit::h_flex()
        .w_full()
        .pt(theme::XS)
        .child(label)
        .when(wide, |line| line.child(stats(Some(p))))
        .when(wide || p.npc, |line| line.child(slot(ROLL).children(roll)))
        .child(
            run_field(initiative(run, index, cx))
                .w(roster::INITIATIVE_FIELD)
                .flex_none(),
        )
        .child(
            slot(kit::IconButton::SIZE * 2.0)
                .flex()
                .children(ties_of(run, index, place, cx)),
        )
        .child(kit::target(
            slot(PLACE).child(kit::secondary_text(place_words)),
            place_name,
        ))
        .child(slot(HERE).child(here))
        .child(
            div()
                .relative()
                .child(kit::layer::body_height_start(theme::M))
                .child(menu(run, index, cx))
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

/// Correct and its fields, how the creature's group starts, and how this row rolls.
fn menu(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> kit::MenuButton {
    let p = &run.state().participants[index];
    let more = ElementId::Name(format!("run-setup-more-{}", p.key).into());
    let more = kit::IconButton::more(more, &p.name).row_shortcut();
    let correct = |field: Option<RowFocus>, cx: &Context<SplatRoot>| {
        on_run(cx, move |run| {
            run.page.correct(index);
            if let Some(field) = field {
                run.focus_row(index, field);
            }
        })
    };
    let mut menu = kit::MenuButton::icon(row_menu_id(&p.key), more)
        .item(kit::MenuItem::new("Correct").on_click(correct(None, cx)))
        .item(kit::MenuItem::new("Heal").on_click(correct(Some(RowFocus::Heal), cx)))
        .item(kit::MenuItem::new("Tag").on_click(correct(Some(RowFocus::Tag), cx)));
    if p.npc {
        use start::{HpBy, InitiativeBy};
        let with = |words: &str, value: Option<String>| match value {
            Some(value) => format!("{words} ({value})"),
            None => words.to_owned(),
        };
        let score = p
            .initiative_bonus
            .map(|bonus| start::score(bonus).to_string());
        let refusal = start::creature_initiative_refusal(run.state(), index);
        for (by, words) in [
            (InitiativeBy::Roll, "Roll initiative".to_owned()),
            (InitiativeBy::Score, with("Initiative score", score)),
        ] {
            let item = kit::MenuItem::new(words)
                .checked(p.initiative_by == by)
                .blocked(refusal.clone())
                .on_click(on_command(cx, Command::InitiativeBy(index, by)));
            menu = menu.item(if by == InitiativeBy::Roll {
                item.heading_before("Every row of this creature")
            } else {
                item
            });
        }
        let average = start::average_hp(p).map(|hp| hp.to_string());
        let dice = start::hp_dice(p).map(|dice| dice.to_string());
        for (by, words) in [
            (HpBy::Average, with("Average HP", average)),
            (HpBy::Rolled, with("Rolled HP", dice)),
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
    menu
}

/// The facts under a name, each with its colour.
fn detail(run: &Run, p: &Participant, wide: bool) -> Vec<(String, gpui::Hsla)> {
    let c = colors();
    let number = |value: Option<i64>| value.map_or_else(|| "—".to_owned(), |n| n.to_string());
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
        let hp = splat_party::combat_sync::fraction(number(p.hp()), number(p.max_hp));
        numbers.push_str(&format!(" · HP {hp}"));
        if p.temporary_hp > 0 {
            numbers.push_str(&format!(" +{} temp", p.temporary_hp));
        }
        numbers.push_str(&format!(" · AC {}", number(p.armor_class)));
    }
    parts.push((numbers, c.muted));
    if let Some((_, word, color)) = crate::design::hp_word(p.hp(), p.max_hp) {
        parts.push((word.to_owned(), theme::color(color)));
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
    parts.extend(
        p.conditions
            .iter()
            .map(|condition| (condition.words(), c.muted)),
    );
    parts
}

/// A typed total is a step as soon as it is a number. Enter goes on to the next missing one.
fn initiative(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> kit::TextField {
    let p = &run.state().participants[index];
    let typed = run.setup_inputs.get(&index).filter(|text| {
        Run::invalid_total(text) || crate::design::parse_signed(text) == p.initiative
    });
    let kept = || p.initiative.map_or_else(String::new, |n| n.to_string());
    let id = ElementId::Name(format!("run-setup-initiative-{}", p.key).into());
    kit::TextField::new(id, typed.cloned().unwrap_or_else(kept))
        .name(format!("Initiative for {}", p.name))
        .tight()
        .focus(run.page.wants_row(&p.key, RowFocus::SetupTotal))
        .on_change(on_value(cx, move |run, words: &str| {
            run.setup_inputs.insert(index, words.to_owned());
            let total = crate::design::parse_signed(words);
            if !Run::invalid_total(words) && total != run.state().participants[index].initiative {
                run.run_command(Command::Initiative(index, total));
            }
        }))
        .on_enter(on_run_plain(cx, move |run| {
            let typed = run.setup_inputs.get(&index);
            if !typed.is_some_and(|words| Run::invalid_total(words)) {
                run.initiative_entered(index);
            }
        }))
}

/// Move a tied row before or after the one it ties with.
fn ties_of(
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
    let state = run.state();
    let p = &state.participants[index];
    let move_to = |to: Option<usize>, icon, relation| {
        let Some(to) = to else {
            let blank = div().size(kit::IconButton::SIZE).flex_none();
            return blank.into_any_element();
        };
        let other = &state.participants[state.order[to]].name;
        let id = ElementId::Name(format!("run-tie-{relation}-{}", p.key).into());
        kit::IconButton::new(id, icon, format!("Move {} {relation} {other}", p.name))
            .on_click(on_command(cx, Command::Move(position, to)))
            .into_any_element()
    };
    vec![
        move_to(up, icons::MOVE_UP, "before"),
        move_to(down, icons::MOVE_DOWN, "after"),
    ]
}
