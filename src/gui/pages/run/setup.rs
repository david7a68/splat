//! Setup: each participant's initiative and presence, then round 1.
use super::{
    Side, arrivals, header, named, on_command, on_run, on_run_plain, on_value, roster, run_field,
};
use crate::encounter_run::{Command, FocusTarget, Panel, RowFocus, Run, start};
use crate::gui::kit::WithTooltip as _;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};
use splat_encounters_ui::encounter_settings::{Grouping, GroupingWords as _};
use splat_party::party_bar::known as number;
use theme::{Density, Type, TypeFace as _, colors};

const ROLL: Pixels = px(64.0);
const HERE: Pixels = px(88.0);
const PLACE: Pixels = px(40.0);
const NO_TOTAL: &str = "Enter a whole number.";

pub(super) const ROW_KEY: &str = "RunSetupRow";

pub(super) fn row_menu_id(key: &str) -> ElementId {
    named(format!("run-setup-menu-{key}"))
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
        let mut people = run.rows().iter();
        if run.page.focus == Some(FocusTarget::FirstMissing)
            && !run.page.lookup_open
            && let Some(index) = people.position(|p| p.initiative.is_none() && p.present)
        {
            run.focus_row(index, RowFocus::SetupTotal);
        }
    }
    let destination = session(root);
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
    let rows = rows(run, window, cx);
    let list = kit::v_flex().flex_1().min_h_0();
    let list = arrivals::drop_zone(list, "run-setup-drop", cx)
        .child(kit::scroll_column("run-setup-rows", rows));
    let notes = super::footer::roster_notes(run, width, cx);
    let alert = header::sync_alert(run, width - theme::L * 2.0, window, cx);
    let notes = not_here(run, cx)
        .into_iter()
        .chain(notes)
        .chain(alert.map(IntoElement::into_any_element))
        .collect::<Vec<_>>();
    let main = kit::v_flex()
        .relative()
        .h_full()
        .w(width)
        .flex_none()
        .child(kit::layer::scroll_room_start(px(0.)))
        .child(top(root, run, destination, begin, width, window, cx))
        .children(faults)
        .child(list)
        .children(kit::panes::message_footer("run-setup-rows", notes))
        .child(kit::layer::room_end());
    super::with_panel(root, Side::Setup, main, (room, reading), window, cx)
}

/// The party members that have no row. One that the DM marked absent has a row.
fn not_here(run: &Run, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let joins = run.members_to_join();
    let missing: Vec<_> = joins.iter().filter(|join| join.absent.is_none()).collect();
    let names: Vec<_> = missing
        .iter()
        .map(|join| join.member.choice_name())
        .collect();
    let (who, are) = match names.as_slice() {
        [] => return None,
        [one] => (one.clone(), "is"),
        [rest @ .., last] => (format!("{} and {last}", rest.join(", ")), "are"),
    };
    let ids: Vec<_> = missing.iter().map(|join| join.member.entry.id).collect();
    let add = kit::Button::secondary("run-setup-add-party", "Add")
        .name(format!("Add {who} to this fight"))
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            let carry = root.app.encounters.carry.clone();
            if let Some(run) = root.app.encounters.run_mut() {
                run.add_missing_party(&ids, &carry);
            }
        }));
    let message = format!("{who} {are} not in this fight.");
    let message = kit::Message::new(crate::design::Tone::Info, message).action(add);
    Some(message.into_any_element())
}

fn top(
    root: &SplatRoot,
    run: &Run,
    destination: AnyElement,
    begin_focus: Option<&gpui::FocusHandle>,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let c = colors();
    let block = run.setup_block();
    let blocked = block.as_ref().map(ToString::to_string);
    let grouping = run.initiative().grouping;
    let roll = |cx: &Context<SplatRoot>, mode: Grouping| on_run(cx, move |run| run.roll_npcs(mode));
    let more = kit::Button::secondary("run-roll-npcs-more", "")
        .icon(icons::DOWN)
        .name("Roll NPC initiative another way")
        .density(Density::Glance);
    let mut modes = kit::MenuButton::new("run-roll-npcs-menu", more).heading("This roll only");
    for mode in Grouping::ALL {
        let item = kit::MenuItem::new(mode.label()).checked(mode == grouping);
        modes = modes.item(item.on_click(roll(cx, mode)));
    }
    let roll = kit::Button::secondary("run-roll-npcs", "Roll NPCs")
        .name("Roll NPC initiative")
        .icon(icons::DICE)
        .density(Density::Glance)
        .when(width >= header::NARROW, |button| button.key("Ctrl+R"))
        .hint(format!("Campaign default: {}", grouping.label()))
        .on_click(roll(cx, grouping));
    let session = run.page.setup_session;
    let begin = kit::Button::primary("run-begin-combat", "Start round 1")
        .density(Density::Glance)
        .when_some(begin_focus, |button, handle| button.focus_handle(handle))
        .blocked(blocked.clone())
        .on_click(kit::clicked(cx, move |root| {
            crate::gui::pages::sessions::fight::launch(root, session, |root, chosen| {
                root.app.begin_round_one(chosen);
                if let Some(run) = root.app.encounters.run_mut()
                    && super::is_running(run)
                {
                    run.page.setup_session = None;
                }
            });
        }));
    let acts = kit::h_flex()
        .gap(theme::S)
        .child(kit::flex_row().gap(px(2.0)).child(roll).child(modes))
        .child(begin);

    let ready = blocked.is_none();
    let words = blocked.unwrap_or_else(|| {
        let first = run.state().first_turn(run.initiative());
        let first = first.map(|at| &run.rows()[run.state().order[at]]);
        let first = first.map(|p| format!(" · {} goes first", p.shown_name()));
        let ties = run.ties().map(|ties| format!(" · {ties}"));
        let (first, ties) = (first.unwrap_or_default(), ties.unwrap_or_default());
        format!("Everyone is ready{first}{ties}")
    });
    // The rows keep their places while the DM types. This says how the fight will go.
    let order = ready.then(|| {
        let rows = run.state().order.iter().map(|row| &run.rows()[*row]);
        let rows = rows.filter(|p| p.starts(run.initiative())).enumerate();
        let rows = rows.map(|(at, p)| format!("{}. {}", at + 1, p.shown_name()));
        Vec::from_iter(rows).join("\n")
    });
    let hint = match order {
        Some(order) => format!("{words}\nTurn order\n{order}"),
        None => words.clone(),
    };
    // A long list starts with the first participant and ends with what they need.
    let line = match block {
        Some(crate::encounter_run::notes::SetupBlock::Need { names, action }) => kit::h_flex()
            .min_w_0()
            .child(kit::text::one_line(Type::Small, c.muted, names).min_w_0())
            .child(kit::secondary_text(format!(" {action}")).flex_none()),
        _ => kit::text::one_line(Type::Small, c.muted, words.clone()),
    };
    let line = kit::named_target(
        line.id("run-setup-ready").with_tooltip(hint),
        gpui::Role::Label,
        words,
    );
    let ready = kit::h_flex()
        .min_w_0()
        .gap(theme::XS)
        .when(ready, |line| {
            line.child(kit::icon(icons::OK, Type::Small, c.muted).flex_none())
        })
        .child(line);
    // A narrow list has room for the name alone. `Start round 1` says that this is Setup.
    let title = match width < header::NARROW {
        true => run.name.clone(),
        false => format!("Setup: {}", run.name),
    };
    header::at_rest(
        root,
        run,
        (title, ready, acts),
        Some(destination),
        width,
        window,
        cx,
    )
}

/// Keep the session and travel day in view. Hover and speech include both full names.
fn session(root: &mut SplatRoot) -> AnyElement {
    let sessions = &root.app.sessions;
    let to = root
        .app
        .encounters
        .run()
        .and_then(|run| sessions.fight_destination(run.page.setup_session));
    let absent = if to.is_some() {
        "Note missing"
    } else {
        "No session"
    };
    let which = to
        .and_then(|id| sessions.place_of(id))
        .map(|at| {
            let note = &sessions.gv_notes()[at];
            if sessions.shares_label(note.id) {
                sessions.relative_file(&note.path)
            } else {
                sessions.short_label(note)
            }
        })
        .unwrap_or_else(|| absent.to_owned());
    let mut name = to
        .and_then(|id| sessions.gv_name_of(id))
        .unwrap_or_else(|| which.clone());
    let day = to.and_then(|id| root.app.setup_day(id)).map(|day| {
        let when = day.split_once(" · ").map_or(day, |(when, _)| when);
        name = format!("{name} · {day}");
        kit::secondary_text(format!(" · {when}")).flex_none()
    });
    // Only the session gives way. Keep the day inside the destination's share of the line.
    let session = kit::text::one_line(Type::Small, colors().muted, which);
    let label = kit::h_flex()
        .child(session.min_w_0())
        .children(day)
        .id("run-setup-session")
        .max_w(gpui::relative(0.45))
        .flex_none();
    kit::named_target(label.with_tooltip(name.clone()), gpui::Role::Label, name).into_any_element()
}

fn rows(run: &Run, window: &mut Window, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let people = run.rows();
    let slots = roster::INITIATIVE_FIELD + kit::IconButton::SIZE * 3.0 + PLACE + HERE;
    let name = div()
        .flex_1()
        .min_w_0()
        .pl(theme::S)
        .overflow_hidden()
        .child(kit::label("PARTICIPANTS", run.state().order.len()));
    let initiative = kit::text(Type::Label, colors().muted, "INITIATIVE");
    let labels = kit::flex_row()
        .h(px(28.0))
        .items_end()
        .child(name)
        .child(div().w(slots).flex_none().child(initiative));
    let set = |index: usize| {
        people[index].initiative.is_some() && !Run::invalid_total(&run.total_text(index))
    };
    let everyone_set = (0..people.len()).all(|index| !people[index].present || set(index));
    let mut rank = 0;
    let mut places = vec![(None, None); people.len()];
    let mut shared = std::collections::HashMap::<&str, usize>::new();
    for (place, &index) in run.state().order.iter().enumerate() {
        if people[index].present {
            let starts = people[index].starts(run.initiative());
            rank += usize::from(starts);
            places[index] = (Some(place), (starts && everyone_set).then_some(rank));
            if let Some(key) = &people[index].shared_roll {
                *shared.entry(key).or_default() += 1;
            }
        }
    }
    let mut column = kit::v_flex().w_full().child(labels);
    for index in run.state().listed() {
        let p = &people[index];
        let place = places[index];
        let key = p.shared_roll.as_deref();
        let together = key
            .and_then(|key| shared.get(key))
            .is_some_and(|count| *count > 1);
        column = column.child(row(run, index, place, together, window, cx));
    }
    column
}

fn row(
    run: &Run,
    index: usize,
    (place, rank): (Option<usize>, Option<usize>),
    shared_roll: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.rows()[index];
    let id = |part: &str| named(format!("run-setup-{part}-{}", p.key));
    let card = matches!(
        run.page.panel,
        Panel::Reference | Panel::Conditions | Panel::Record
    );
    let card = card || (run.page.reading_column && run.page.panel != Panel::Groups);
    let selected = run.page.selected == index && card;
    let mut detail = detail(run, index);
    if shared_roll && p.present {
        detail.push(("Shared roll".to_owned(), colors().muted));
    }
    let name = p.name.clone();
    let facts: Vec<_> = detail.iter().map(|(words, _)| words.as_str()).collect();
    let row_name = format!("{name} · {}", facts.join(" · "));
    let select = |cx: &Context<SplatRoot>| on_run(cx, move |run| run.page.select_setup(index));
    let label = div()
        .id(id("row"))
        .aria_selected(selected)
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .min_h(Density::Scan.control())
        .px(theme::S)
        .cursor_pointer()
        .child(kit::target(
            // A long name takes a second line. The controls beside it stay clear.
            kit::body_text(name.clone())
                .text_size(Type::Name.size_px())
                .min_w_0(),
            format!("Name of {name}"),
        ))
        .on_click(select(cx));
    let label = kit::named_target(label, gpui::Role::Button, row_name);
    let label = kit::target(label, name.clone());
    let focus = kit::focus::own_stop(&id("row"), window, cx);
    if run.page.focus == Some(FocusTarget::Roster) && run.key_row() == index {
        window.focus(&focus, cx);
    }
    let label = kit::focus::stop(label, id("row"), Some(focus), kit::focus::Ring::Border);
    let detail = detail.into_iter();
    let detail = detail.map(|(words, color)| kit::text(Type::Small, color, words));
    let detail = div()
        .id(id("detail"))
        .child(kit::fact::dotted_facts(detail))
        .px(theme::S)
        .pb(theme::XS)
        .cursor_pointer()
        .on_click(select(cx));
    let detail = kit::target_as(
        detail,
        format!("Detail of {name}"),
        Some(gpui::Role::Button),
    );
    let wrong = Run::invalid_total(&run.total_text(index)).then(|| {
        let words = kit::text(Type::Small, colors().result.warning, NO_TOTAL);
        // It starts under the start of its field.
        div()
            .flex_none()
            .w(roster::INITIATIVE_FIELD + kit::IconButton::SIZE * 3.0 + PLACE + HERE)
            .child(kit::target(words, format!("{name}: {NO_TOTAL}")))
    });
    let detail = kit::flex_row()
        .child(detail.flex_1().min_w_0())
        .children(wrong);
    let npc = p.npc;
    let roll = (npc || p.initiative.is_none()).then(|| {
        let missing = p.initiative_bonus.is_none();
        kit::Button::quiet(id("roll"), "Roll")
            .icon(icons::DICE)
            .density(Density::Scan)
            .name(format!("Roll for {name}"))
            .blocked(missing.then_some("Set an initiative bonus, or type a total."))
            .on_click(on_run(cx, move |run| {
                run.run_command(Command::RollInitiative(index));
                // A player with a number has no `Roll`, so the keyboard goes on.
                if !npc {
                    run.initiative_entered(index);
                }
            }))
    });
    let another = p.npc.then(|| {
        kit::Button::quiet(id("another"), "+1")
            .density(Density::Scan)
            .name(format!("Add one more {name}"))
            .blocked(run.one_more(index).err())
            .on_click(on_run(cx, move |run| run.add_one_more(index)))
    });
    let slot = |width: Pixels| div().w(width).flex_none();
    let here = kit::Checkbox::new(id("absent"), "Here", p.present)
        .name(format!("Here: {name}"))
        .on_click(on_run(cx, move |run| run.toggle_turns(index)));
    let place_words = rank
        .map(|rank| crate::design::ordinal(rank as i64))
        .unwrap_or_default();
    let place_name = format!("Place of {name}: {place_words}");
    let line = kit::h_flex()
        .w_full()
        .pt(theme::XS)
        .child(label)
        .children(another)
        .children(roll.map(|roll| slot(ROLL).child(roll)))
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
        .child(menu(run, index, window, cx));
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

fn menu(run: &Run, index: usize, window: &Window, cx: &mut Context<SplatRoot>) -> kit::MenuButton {
    let p = &run.rows()[index];
    let more = named(format!("run-setup-more-{}", p.key));
    let more = kit::IconButton::more(more, &p.name).row_shortcut();
    let menu = kit::MenuButton::new(row_menu_id(&p.key), more);
    if !menu.is_open(window, cx) {
        return menu;
    }
    let menu = match roster::player_sheet(p) {
        Some(sheet) => menu.heading(sheet),
        None => menu,
    };
    let correct = |field: Option<RowFocus>, cx: &Context<SplatRoot>| {
        on_run(cx, move |run| {
            run.page.correct(index);
            if let Some(field) = field {
                run.focus_row(index, field);
            }
        })
    };
    let mut menu = menu
        .item(kit::MenuItem::new("Edit").on_click(correct(None, cx)))
        .item(kit::MenuItem::new("Heal").on_click(correct(Some(RowFocus::Heal), cx)))
        .item(kit::MenuItem::new("Short note").on_click(correct(Some(RowFocus::Tag), cx)));
    if p.npc {
        use start::{HpBy, InitiativeBy};
        let with = |words: &str, value: Option<String>| match value {
            Some(value) => format!("{words} ({value})"),
            None => words.to_owned(),
        };
        let state = run.state();
        let rows = start::creature_rows(state, index);
        let score = start::common(state, &rows, |p| p.initiative_bonus)
            .map(|bonus| start::score(bonus).to_string());
        let initiative = start::common(state, &rows, |p| Some(p.initiative_by));
        let item = |words: String, by: InitiativeBy| {
            kit::MenuItem::new(words)
                .checked(initiative == Some(by))
                .blocked(start::creature_initiative_refusal(state, &rows, by))
                .on_click(on_command(cx, Command::InitiativeBy(index, by)))
        };
        let roll = item("Roll initiative".to_owned(), InitiativeBy::Roll);
        menu = menu
            .item(roll.heading_before(format!("For every {}", p.definition.name)))
            .item(item(with("Initiative score", score), InitiativeBy::Score));
        let average = start::common(state, &rows, start::average_hp).map(|hp| hp.to_string());
        let dice = start::common(state, &rows, start::hp_dice);
        let hp = start::common(state, &rows, |p| Some(p.hp_by));
        for (by, words) in [
            (HpBy::Average, with("Average HP", average)),
            (HpBy::Rolled, with("Rolled HP", dice)),
        ] {
            menu = menu.item(
                kit::MenuItem::new(words)
                    .checked(hp == Some(by))
                    .blocked(start::creature_hp_refusal(run.state(), index, by))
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
    let item = |mode: i8| {
        kit::MenuItem::new(crate::encounter_run::mode_label(mode))
            .checked(mode == p.initiative_mode)
            .on_click(on_command(cx, Command::RollMode(index, mode)))
    };
    menu.item(item(-1).heading_before("Initiative roll"))
        .item(item(0))
        .item(item(1))
        .item(roster::remove_item().on_click(on_command(cx, Command::Remove(index))))
}

fn detail(run: &Run, index: usize) -> Vec<(String, gpui::Hsla)> {
    let c = colors();
    let p = &run.rows()[index];
    let mut parts = Vec::new();
    let mut also = |on: bool, words: String| parts.extend(on.then_some((words, c.muted)));
    also(!p.tag.is_empty(), format!("Note: {}", p.tag));
    let known = ["party", "enemies"].contains(&p.side.as_str());
    also(known, crate::design::reader::human_label(&p.side));
    let hp = splat_party::combat_sync::fraction(number(p.hp()), number(p.max_hp));
    also(true, format!("HP {hp}"));
    also(
        p.temporary_hp > 0,
        crate::design::temp_hp_text(p.temporary_hp),
    );
    also(true, format!("AC {}", number(p.armor_class)));
    let perception = roster::perception(p);
    also(perception.is_some(), format!("PP {}", number(perception)));
    also(
        p.initiative_by == start::InitiativeBy::Score,
        "Initiative score".into(),
    );
    also(p.hp_by == start::HpBy::Rolled, "Rolled HP".into());
    parts.extend(roster::States::new(run, index).colored());
    parts
}

fn initiative(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> kit::TextField {
    let p = &run.rows()[index];
    let id = named(format!("run-setup-initiative-{}", p.key));
    kit::TextField::new(id, run.total_text(index))
        .name(format!("Initiative for {}", p.name))
        .warning(Run::invalid_total(&run.total_text(index)).then_some(NO_TOTAL.into()))
        .tight()
        .focus(run.page.wants_row(&p.key, RowFocus::SetupTotal))
        .on_change(on_value(cx, move |run, words: &str| {
            run.edit_total(index, words);
        }))
        .on_enter(on_run_plain(cx, move |run| {
            if !Run::invalid_total(&run.total_text(index)) {
                run.initiative_entered(index);
            }
        }))
}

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
    let who = p.shown_name();
    let move_to = |to: Option<usize>, icon, relation| {
        let id = named(format!("run-tie-{relation}-{}", p.key));
        let Some(to) = to else {
            let name = format!("Move {who} {relation} the tie");
            let end = kit::IconButton::new(id, icon, name);
            return end
                .blocked(Some("No row with this total is there."))
                .into_any_element();
        };
        let other = state.participants[state.order[to]].shown_name();
        kit::IconButton::new(id, icon, format!("Move {who} {relation} {other}"))
            .on_click(cx.listener(move |root: &mut SplatRoot, event, _, cx| {
                if let Some(run) = root.app.encounters.run_mut() {
                    run.run_command(Command::Move(position, to));
                    // The arrow keeps the keyboard only while it can go on.
                    let onward = run.setup_tie_directions_at(index, to);
                    let onward = onward.map(|(_, up, down)| if to < position { up } else { down });
                    let by_key = matches!(event, gpui::ClickEvent::Keyboard(_));
                    if !(by_key && onward.flatten().is_some()) && run.setup_blocked().is_none() {
                        run.page.focus = Some(FocusTarget::Begin);
                    }
                }
                cx.notify();
            }))
            .into_any_element()
    };
    vec![
        move_to(up, icons::MOVE_UP, "before"),
        move_to(down, icons::MOVE_DOWN, "after"),
    ]
}
