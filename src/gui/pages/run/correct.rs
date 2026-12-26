//! The card's Conditions and Edit tabs.
use super::{named, on_command, on_run, on_run_plain, on_value, run_field};
use crate::encounter_run::rolling::SAVES;
use crate::encounter_run::{
    Command, Field, FocusTarget, MAX_FROM_SHEET, Panel, Participant, Phase, RowFocus, Run, view,
};
use crate::gui::kit::WithTooltip;
use crate::gui::pages::party::sync_editor;
use crate::gui::{SplatRoot, icons, kit, theme};
use crate::rolls::Ask;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    div, prelude::*, px,
};
use splat::content::dice_text::{D20, RollLink};
use splat_party::combat_sync::CONDITIONS;
use theme::{Density, Type, colors};

const LABEL: Pixels = px(110.0);

pub(super) fn conditions(
    run: &Run,
    index: usize,
    width: Pixels,
    focus: &[gpui::FocusHandle],
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.rows()[index];
    let width = width.min(theme::FORM_WIDTH);
    let columns = if width >= px(280.0) { 2 } else { 1 };
    let choice = (width - theme::XS * (columns - 1) as f32) / columns as f32;
    let mut grid = kit::flex_row()
        .flex_wrap()
        .gap(theme::XS)
        .max_w(theme::FORM_WIDTH)
        .on_key_down(super::keys::listener(cx, move |root, event, window, cx| {
            grid_keys(root, columns, event, window, cx);
        }));
    let name_of = |key: &str| run.name_even_if_gone(key);
    let rows = run.subjects();
    let some = |have: usize| format!("{have} of {} targets", rows.len());
    for (at, (_, name)) in CONDITIONS.iter().enumerate() {
        // The others get what some targets have. What all have goes from all.
        let toggles = rows
            .iter()
            .map(|row| view::condition_toggle(&run.rows()[*row], *row, name));
        let (has, lacks): (Vec<_>, Vec<_>) = toggles.partition(|(has, _)| has.is_some());
        let (have, selected) = (has.len(), lacks.is_empty());
        let condition = has.first().and_then(|(condition, _)| *condition);
        // A partial selection adds the condition at its starting level. The
        // level a target already has belongs with the count in that case.
        let level = condition
            .and_then(|c| view::exhaustion(c.name()))
            .filter(|level| {
                has.iter()
                    .all(|(held, _)| held.and_then(|c| view::exhaustion(c.name())) == Some(*level))
            });
        let condition = condition.filter(|_| rows.len() == 1);
        let command = if selected { has } else { lacks };
        let command = view::on_each(command.into_iter().map(|(_, command)| command).collect());
        let counted = condition.filter(|condition| condition.count().is_some());
        let shown = counted.map_or_else(
            || splat_content::combat::condition_label(name, level.filter(|_| selected)),
            |condition| condition.words(),
        );
        let clock = counted.and_then(|condition| condition.clock_words(name_of));
        let clock = clock.or_else(|| {
            (have > 0 && !selected).then(|| match level {
                Some(level) => format!("{} at level {level}", some(have)),
                None => some(have),
            })
        });
        let id = named(format!("run-condition-{name}"));
        let toggle = kit::Button::quiet(id, shown)
            .icon(if selected { icons::OK } else { icons::ADD })
            .name(*name)
            .density(Density::Read)
            .selected(selected)
            .focus_handle(&focus[at])
            .on_click(Box::new(cx.listener(
                move |root: &mut SplatRoot, event: &gpui::ClickEvent, _, cx| {
                    let run = root.app.encounters.run_mut().expect("the fight on screen");
                    run.run_command(command.clone());
                    if by_enter(event) && super::is_running(run) {
                        run.page.show(Panel::Reference);
                        run.follow_with_keyboard();
                    }
                    cx.notify();
                },
            )));
        grid = grid.child(
            kit::v_flex()
                .w(choice)
                .flex_none()
                .items_start()
                .child(toggle)
                .children(clock.map(kit::secondary_text)),
        );
    }
    let mut names = p.conditions.iter().map(|c| c.name());
    let exhaustion = names.find_map(view::exhaustion);
    let exhaustion = exhaustion.filter(|_| rows.len() == 1).map(|level| {
        let step = |up: bool| on_run(cx, move |run| run.step_exhaustion(index, up));
        let down = kit::IconButton::new("run-exhaustion-down", icons::SUBTRACT, "Lower exhaustion");
        let up = kit::IconButton::new("run-exhaustion-up", icons::ADD, "Raise exhaustion")
            .blocked((level >= 6).then_some("Exhaustion stops at 6."));
        kit::h_flex()
            .gap(theme::S)
            .child(kit::body_text("Exhaustion level"))
            .child(down.on_click(step(false)))
            .child(kit::text(Type::Strong, colors().text, level.to_string()))
            .child(up.on_click(step(true)))
    });
    // One line for the same words on several targets. The same words two times on one row are two.
    let mut others: Vec<(String, Vec<Command>)> = Vec::new();
    for &row in &rows {
        for (at, words) in view::other_effects(&run.rows()[row], name_of) {
            let remove = Command::RemoveCondition(row, at);
            let own = |it: &Command| matches!(it, Command::RemoveCondition(of, _) if *of == row);
            let mut lines = others.iter_mut();
            match lines.find(|(same, all)| *same == words && !all.iter().any(own)) {
                Some((_, removes)) => removes.push(remove),
                None => others.push((words, vec![remove])),
            }
        }
    }
    let others = others
        .into_iter()
        .enumerate()
        .map(|(at, (mut words, removes))| {
            if removes.len() < rows.len() {
                words = format!("{words} · {}", some(removes.len()));
            }
            let id = named(format!("run-effect-remove-{at}"));
            let remove = kit::Button::quiet(id, "Remove")
                .of_line(words.clone())
                .density(Density::Read)
                .on_click(on_command(cx, view::on_each(removes)));
            kit::h_flex()
                .gap(theme::S)
                .min_h(Density::Read.control())
                .child(div().flex_1().min_w_0().child(kit::body_text(words)))
                .child(remove)
        });
    let others: Vec<_> = others.collect();
    let typed = run.typed(&p.key, Field::Effect);
    let empty = typed.is_none_or(|words| words.trim().is_empty());
    let key = p.key.clone();
    let add = kit::Button::secondary("run-other-effect-add", "Add")
        .density(Density::Read)
        .blocked(empty.then_some("Type an effect first."))
        .on_click(on_run(cx, move |run| run.submit_effect(&key)));
    let words = ("run-other-effect", "Other effect…", false);
    let mut field = super::dock::effect_field(run, index, words, cx).into_iter();
    kit::v_flex()
        .gap(theme::XS)
        .child(grid)
        .children(exhaustion)
        .child(kit::group_heading("Other effects", 0, false))
        .children(others)
        .child(
            kit::h_flex()
                .gap(theme::XS)
                .max_w(theme::FORM_WIDTH)
                .children(field.next())
                .child(add),
        )
        .children(field)
        .child(
            kit::help(view::CONDITIONS_HELP)
                .id("run-conditions-help")
                .with_tooltip(view::CONDITIONS_HINT),
        )
        .into_any_element()
}

fn by_enter(event: &gpui::ClickEvent) -> bool {
    use gpui::{ClickEvent, KeyboardButton};
    matches!(event, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Enter)
}

fn grid_keys(
    root: &mut SplatRoot,
    columns: usize,
    event: &gpui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let key = &event.keystroke;
    let handles = &root.pages.run.conditions_focus;
    let at = handles.iter().position(|handle| handle.is_focused(window));
    let Some(at) = at.filter(|_| !key.modifiers.modified()) else {
        return;
    };
    let next = match key.key.as_str() {
        "up" => at.checked_sub(columns).unwrap_or(at),
        "down" => at + columns,
        "left" => at.saturating_sub(1),
        "right" => at + 1,
        // A number is an amount.
        key if key.chars().all(|c| c.is_ascii_digit()) => return,
        _ => {
            let words = |row: usize| CONDITIONS[row].1;
            if kit::focus::type_ahead(key, at, handles, words, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
    };
    if let Some(handle) = handles.get(next) {
        window.focus(handle, cx);
    }
    cx.stop_propagation();
}

pub(super) fn render(
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.rows()[index];
    let sync = run.syncs().get(&index);
    let connected = run.connected || run.simulate_connection;
    let synced = sync.is_some_and(|sync| sync.ready());
    let setup = run.state().phase == Phase::Setup;
    let values = [p.hp(), p.max_hp, p.initiative_bonus.filter(|_| setup)];
    let digits = values.into_iter().flatten().map(kit::stepper::digits).max();
    let well = kit::stepper::well_for(window, digits.unwrap_or(1).max(3) + 1);
    let number = |label, value, range| Number {
        label,
        id: format!("run-correct-{label}-{}", p.key),
        value,
        range,
        signed: false,
        can_clear: false,
        locked: false,
        wanted: false,
        well,
    };
    let can_clear = setup || !p.present;
    let hp = Number {
        can_clear,
        wanted: run.page.wants_row(&p.key, RowFocus::CurrentHp),
        ..number("Current HP", p.hp(), 0..=p.max_hp.unwrap_or(1_000_000))
    };
    let max = Number {
        can_clear,
        locked: synced,
        ..number(
            "Maximum HP",
            p.max_hp,
            p.hp().unwrap_or(1).max(1)..=1_000_000,
        )
    };
    let mut column = kit::v_flex()
        .gap(theme::S)
        .max_w(theme::FORM_WIDTH)
        .child(kit::group_heading("HP", 0, true));
    if synced {
        let words = format!("Current HP syncs with {} on D&D Beyond.", p.shown_name());
        column = column.child(kit::help(words));
    }
    column = column
        .child(hp.row(
            cx,
            move |p, value| Command::Health(index, value, p.max_hp),
            index,
        ))
        .child(max.row(
            cx,
            move |p, value| Command::Health(index, p.hp(), value),
            index,
        ))
        .when(synced, |column| column.child(kit::help(MAX_FROM_SHEET)))
        .when(setup, |column| {
            column.child(typed_row(run, p, Field::Heal, cx))
        });
    let life = sync
        .filter(|sync| sync.ready() && connected)
        .and_then(|sync| sync_editor::run_life(index, sync, (LABEL + theme::XS, well), window, cx));
    if let Some(fields) = life {
        column = column.child(fields);
    } else {
        let temp = number("Temporary HP", Some(p.temporary_hp), 0..=1_000_000);
        let set = move |_: &Participant, value: Option<i64>| {
            Command::TempHp(index, value.unwrap_or_default())
        };
        column = column.child(temp.row(cx, set, index));
    }
    column = column
        .child(kit::help(
            "At 0 HP concentration ends. You resolve conditions, death saves and recovery.",
        ))
        .child(kit::group_heading("Initiative", 0, false));
    column = if setup {
        let bonus = Number {
            signed: true,
            can_clear: true,
            ..number("Initiative bonus", p.initiative_bonus, -1_000..=1_000)
        };
        column.child(bonus.row(cx, move |_, value| Command::Bonus(index, value), index))
    } else {
        column.children(initiative_rows(run, index, window, cx))
    };
    column = column
        .child(kit::group_heading("Notes", 0, false))
        .child(typed_row(run, p, Field::Tag, cx))
        .child(kit::help("The short note stands after the name."))
        .child(typed_row(run, p, Field::Note, cx));
    if !p.notes.is_empty() {
        column = column
            .child(kit::secondary_text("Notes so far"))
            .child(kit::body_text(p.notes.clone()));
    }
    if p.definition.fields.contains_key("splat_external") {
        let settings = if connected {
            sync_editor::panel(index, sync, &p.shown_name(), window, cx)
        } else {
            kit::Link::new("run-sync-connect", "Connect D&D Beyond")
                .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                    root.app.open_sign_in()
                }))
                .into_any_element()
        };
        column = column
            .child(kit::group_heading("D&D Beyond combat sync", 0, false))
            .child(settings);
    }
    column.into_any_element()
}

fn initiative_rows(
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> [AnyElement; 2] {
    let c = colors();
    let p = &run.rows()[index];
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
    let text = run.total_text(index);
    let total = crate::design::parse_signed(&text);
    let invalid = Run::invalid_total(&text).then_some("Enter a whole number.");
    let same = total.is_none() || total == p.initiative;
    let reason = invalid.or(same.then_some("Type a new total first."));
    let set = move |run: &mut Run| run.submit_total(index);
    let id = named(format!("run-correct-initiative-{}", p.key));
    let field = kit::TextField::new(id, text)
        .placeholder("Total")
        .focus_selected(run.page.wants_row(&p.key, RowFocus::CorrectTotal))
        .name(format!("Initiative for {}", p.name))
        .on_change(on_value(cx, move |run, words: &str| {
            run.edit_total(index, words);
        }))
        .on_enter(on_run_plain(cx, set))
        .when(run.typed(&p.key, Field::Total).is_some(), |field| {
            field.on_escape(on_run_plain(cx, move |run| run.cancel_total(index)))
        });
    let button = kit::Button::secondary("run-set-initiative", "Set initiative")
        .density(Density::Read)
        .blocked(reason)
        .on_click(on_run(cx, set));
    let label = div().w(LABEL + kit::stepper::well_offset());
    let row = kit::wrapping_row()
        .gap(theme::XS)
        .child(label.child(kit::secondary_text("Initiative")))
        .child(run_field(field).w(kit::stepper::well_for(window, 3)))
        .child(button);
    let words = match invalid {
        Some(reason) => kit::text(Type::Small, c.result.warning, reason),
        None => kit::text(Type::Small, color, words),
    };
    [row.into_any_element(), words.into_any_element()]
}

fn labelled(label: &'static str) -> gpui::Div {
    let label = div().w(LABEL).flex_none().child(kit::secondary_text(label));
    kit::h_flex().gap(theme::XS).child(label)
}

/// The counts and the roll of a death save. A press on a circle sets the count, and a press on the
/// last full one takes it back.
fn death_parts(
    run: &Run,
    index: usize,
    cx: &mut Context<SplatRoot>,
) -> (kit::Button, [(&'static str, gpui::Div); 2]) {
    let p = &run.rows()[index];
    let name = p.name.clone();
    let roll = kit::Button::quiet("run-death-roll", "Roll")
        .name("Roll a death save")
        .density(Density::Read)
        .icon(icons::DICE)
        .hint(death_help(run))
        .on_click(on_run(cx, move |run| {
            let save = RollLink::d20(D20::DeathSave, 0, "");
            let entry = name.as_str().into();
            let ask = Ask::action(None, &entry, save, None);
            run.roll_link(Ask {
                roller: Some(index),
                ..ask
            });
            if run.answers_death_saves() {
                // The answer stands over the card, and Enter marks it. A reading column has the
                // Log and the plan beside the card.
                let beside = matches!(run.page.panel, Panel::Log | Panel::Encounter);
                if !(run.page.reading_column && beside) {
                    run.page.show(Panel::Reference);
                }
                run.page.focus = Some(FocusTarget::Amount);
            }
        }));
    let [failed, saved] = SAVES;
    let counts = [(saved, p.successes), (failed, p.failures)];
    let counts = counts.map(|((label, made), count)| {
        let circles = (1..=3).map(|at: u8| {
            let id = named(format!("run-death-{label}-{at}-{}", p.key));
            let to = if at == count { at - 1 } else { at };
            let face = if at <= count { "●" } else { "○" };
            kit::Button::quiet(id, face)
                .name(format!("{label} {at} of 3"))
                .hint(format!("Set {} to {to}", label.to_lowercase()))
                .density(Density::Read)
                .compact()
                .on_click(on_run(cx, move |run| {
                    let p = &run.rows()[index];
                    run.run_command(match made {
                        true => Command::DeathSaves(index, to, p.failures),
                        false => Command::DeathSaves(index, p.successes, to),
                    });
                }))
        });
        let circles = Vec::from_iter(circles);
        (label, kit::h_flex().flex_none().children(circles))
    });
    (roll, counts)
}

fn death_help(run: &Run) -> &'static str {
    match run.answers_death_saves() {
        true => "Roll says what the die means. Enter marks it.",
        false => "Roll shows the die only. Mark the result yourself.",
    }
}

/// One line in the head of the card, with the marks that the row has.
pub(super) fn death_saves_line(
    run: &Run,
    index: usize,
    room: Pixels,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let (roll, counts) = death_parts(run, index, cx);
    let counts = counts.map(|(label, circles)| {
        kit::h_flex()
            .flex_none()
            .child(kit::secondary_text(label))
            .child(circles)
    });
    let roll = match room < px(360.0) {
        true => roll.glyph(icons::DICE),
        false => roll,
    };
    kit::h_flex().gap(theme::S).children(counts).child(roll)
}

pub(super) fn death_saves(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> gpui::Div {
    let (roll, counts) = death_parts(run, index, cx);
    let counts = counts.map(|(label, circles)| labelled(label).child(circles));
    // The panel names no creature of several targets.
    let title = match run.several() {
        Some(_) => format!("Death saves: {}", run.rows()[index].shown_name()),
        None => "Death saves".to_owned(),
    };
    kit::v_flex()
        .gap(theme::XS)
        .child(kit::group_heading(&title, 0, true))
        .children(counts)
        .child(kit::button::line([roll]))
        .child(kit::help(death_help(run)))
}

/// Words for one participant, with the button that takes them.
fn typed_row(run: &Run, p: &Participant, field: Field, cx: &mut Context<SplatRoot>) -> gpui::Div {
    type Set = fn(&mut Run, &str);
    let own = if field == Field::Tag { &*p.tag } else { "" };
    let text = run.typed(&p.key, field).unwrap_or(own);
    let named = |part: &str| named(format!("run-correct-{field:?}{part}-{}", p.key));
    let who = &p.name;
    let empty = |hint: &str, now: &str| (text.trim() == now).then(|| hint.to_owned());
    let (label, placeholder, name, width, focus, words, set, blocked): (_, _, _, _, _, _, Set, _);
    match field {
        Field::Heal => {
            (label, placeholder, name) = ("Heal", "Amount", format!("Heal {who} by"));
            (width, focus, words) = (px(72.0), RowFocus::Heal, "Heal");
            (set, blocked) = (Run::heal_in_setup, run.setup_heal(&p.key).err());
        }
        Field::Tag => {
            (label, placeholder, name) =
                ("Short note", "Red base", format!("Short note for {who}"));
            (width, focus, words) = (px(160.0), RowFocus::Tag, "Set short note");
            (set, blocked) = (Run::set_tag, empty("Type a new short note first.", &p.tag));
        }
        _ => {
            (label, placeholder, name) = ("", "What happened", "Note".to_owned());
            (width, focus, words) = (px(0.0), RowFocus::Note, "Add note");
            (set, blocked) = (Run::add_note, empty("Type a note first.", ""));
        }
    }
    let set = |cx| {
        let key = p.key.clone();
        on_run_plain(cx, move |run| set(run, &key))
    };
    let (key, press) = (p.key.clone(), set(cx));
    let left = p.key.clone();
    let entry = kit::TextField::new(named(""), text.to_owned())
        .placeholder(placeholder)
        .name(name)
        .focus(run.page.wants_row(&p.key, focus))
        .on_change(on_value(cx, move |run, words: &str| {
            run.type_in(&key, field, words);
        }))
        .on_enter(set(cx));
    // A note can be long, so Escape leaves its words.
    let changed = field != Field::Note && run.typed(&p.key, field).is_some();
    let entry = entry.when(changed, |entry| {
        entry.on_escape(on_run_plain(cx, move |run| {
            run.take_typed(&left, field);
        }))
    });
    let button = kit::Button::secondary(named("-button"), words)
        .density(Density::Read)
        .blocked(blocked)
        .on_click(move |_, window, cx| press(window, cx));
    let entry = run_field(entry);
    let row = if label.is_empty() {
        kit::h_flex().gap(theme::XS).child(entry.flex_1())
    } else {
        labelled(label).child(entry.w(width))
    };
    row.child(button)
}

struct Number {
    label: &'static str,
    id: String,
    value: Option<i64>,
    range: std::ops::RangeInclusive<i64>,
    signed: bool,
    can_clear: bool,
    locked: bool,
    wanted: bool,
    well: Pixels,
}

impl Number {
    fn row(
        self,
        cx: &mut Context<SplatRoot>,
        make: impl Fn(&Participant, Option<i64>) -> Command + Clone + 'static,
        index: usize,
    ) -> impl IntoElement {
        let label = self.label;
        let locked = self.locked.then_some(MAX_FROM_SHEET);
        let set = move |run: &mut Run, value| {
            let command = make(&run.rows()[index], value);
            run.run_command(command);
        };
        let button = |words: &'static str, to: Option<i64>| {
            let set = set.clone();
            kit::Button::quiet(named(format!("{label}-{words}")), words)
                .name(format!("{words} {label}"))
                .density(Density::Read)
                .blocked(locked)
                .on_click(on_run(cx, move |run| set(run, to)))
        };
        let row = labelled(label);
        let Some(number) = self.value else {
            let first = (*self.range.start()).max(0);
            return row
                .child(kit::secondary_text("Unknown"))
                .child(button("Set", Some(first)));
        };
        let clear = self.can_clear.then(|| button("Clear", None));
        let id = named(self.id);
        let stepper = kit::Stepper::new(id, label, number, self.range)
            .well(self.well)
            .blocked(locked)
            .focus_selected(self.wanted)
            .on_enter_or_leave(on_value(cx, move |run, to: &i64| set(run, Some(*to))));
        let stepper = if self.signed {
            stepper.signed()
        } else {
            stepper
        };
        row.child(run_field(stepper)).children(clear)
    }
}
