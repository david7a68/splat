//! The card's Conditions and Correct tabs.
use super::{on_command, on_run, on_run_plain, on_value, run_field};
use crate::encounter_run::{Command, MAX_FROM_SHEET, Participant, Phase, RowFocus, Run, view};
use crate::gui::kit::WithTooltip;
use crate::gui::pages::party::sync_editor;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};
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
    let p = &run.state().participants[index];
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
    let name_of = |key: &str| {
        let mut people = run.state().participants.iter();
        people
            .find(|other| other.key == key)
            .map(Participant::shown_name)
    };
    for (at, (_, name)) in CONDITIONS.iter().enumerate() {
        let (condition, command) = view::condition_toggle(p, index, name);
        let selected = condition.is_some();
        let counted = condition.filter(|condition| condition.count().is_some());
        let shown = counted.map_or_else(|| (*name).to_owned(), |condition| condition.words());
        let clock = counted.and_then(|condition| condition.clock_words(name_of));
        let id = ElementId::Name(format!("run-condition-{name}").into());
        let toggle = kit::Button::quiet(id, shown)
            .icon(if selected { icons::OK } else { icons::ADD })
            .name(*name)
            .density(Density::Read)
            .selected(selected)
            .focus_handle(&focus[at])
            .on_click(on_command(cx, command));
        grid = grid.child(
            kit::v_flex()
                .w(choice)
                .flex_none()
                .items_start()
                .child(toggle)
                .children(clock.map(kit::secondary_text)),
        );
    }
    let exhaustion = p
        .conditions
        .iter()
        .find(|c| c.name().starts_with("Exhaustion"));
    let exhaustion = exhaustion.map(|condition| {
        let level = view::exhaustion_level(condition.name());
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
    let others = view::other_effects(p, name_of)
        .into_iter()
        .map(|(at, words)| {
            let id = ElementId::Name(format!("run-effect-remove-{at}").into());
            let remove = kit::Button::quiet(id, "Remove")
                .density(Density::Read)
                .on_click(on_command(cx, Command::RemoveCondition(index, at)));
            kit::h_flex()
                .gap(theme::S)
                .min_h(Density::Read.control())
                .child(div().flex_1().min_w_0().child(kit::body_text(words)))
                .child(remove)
        });
    let others: Vec<_> = others.collect();
    let empty = run
        .effect_fields
        .get(&p.key)
        .is_none_or(|field| field.words.trim().is_empty());
    let key = p.key.clone();
    let add = kit::Button::secondary("run-other-effect-add", "Add")
        .density(Density::Read)
        .blocked(empty.then_some("Type an effect first."))
        .on_click(on_run(cx, move |run| run.submit_effect(&key, false)));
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

/// The arrows move over the conditions, and a letter goes to the next one that starts with it.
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
        _ => {
            let initial = |row: usize| kit::focus::initial(CONDITIONS[row].1);
            match kit::focus::type_ahead(key, at, CONDITIONS.len(), initial) {
                Some(next) => next,
                None => return,
            }
        }
    };
    if let Some(handle) = handles.get(next) {
        window.focus(handle, cx);
    }
    cx.stop_propagation();
}

/// HP, initiative, the tag, the DM's notes and the sheet's sync.
pub(super) fn render(
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.state().participants[index];
    let sync = run.syncs().get(&index);
    let connected = run.connected || run.simulate_connection;
    let synced = sync.is_some_and(|sync| sync.ready());
    let setup = run.state().phase == Phase::Setup;
    // One well for every value, so the values and their Clear start at one x.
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
        well,
    };
    let can_clear = setup || !p.present;
    // The range of each HP follows the other, so no step makes a pair that cannot be.
    let hp = Number {
        can_clear,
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
        .when(setup, |column| column.child(heal_row(run, index, cx)));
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
        if p.shows_death_saves() {
            let successes = number("Successes", Some(i64::from(p.successes)), 0..=3);
            let failures = number("Failures", Some(i64::from(p.failures)), 0..=3);
            let count = |value: Option<i64>| value.unwrap_or_default() as u8;
            column = column
                .child(kit::group_heading("Death saves", 0, false))
                .child(successes.row(
                    cx,
                    move |p, value| Command::DeathSaves(index, count(value), p.failures),
                    index,
                ))
                .child(failures.row(
                    cx,
                    move |p, value| Command::DeathSaves(index, p.successes, count(value)),
                    index,
                ));
        }
    }
    column = column
        .child(kit::help(
            "You resolve conditions, Concentration, death saves and recovery. Zero HP does not remove a turn.",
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
        .child(tag_row(run, index, cx))
        .child(kit::group_heading("DM notes", 0, false))
        .child(note_row(run, index, cx));
    if !p.notes.is_empty() {
        column = column
            .child(kit::secondary_text("Notes so far"))
            .child(kit::body_text(p.notes.clone()));
    }
    if p.definition.fields.contains_key("splat_external") {
        let settings = if connected {
            let host = sync_editor::Host::Run(index);
            sync_editor::panel(host, sync, &p.shown_name(), None, window, cx)
        } else {
            kit::Link::new("run-sync-connect", "Connect D&D Beyond")
                .on_click(on_run(cx, |run| run.page.wants_sign_in = true))
                .into_any_element()
        };
        column = column
            .child(kit::group_heading("D&D Beyond combat sync", 0, false))
            .child(settings);
    }
    column.into_any_element()
}

/// The total typed for the initiative, and what a new one does to the order.
fn initiative_rows(
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> [AnyElement; 2] {
    let c = colors();
    let p = &run.state().participants[index];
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
    let id = ElementId::Name(format!("run-correct-initiative-{}", p.key).into());
    let field = kit::TextField::new(id, text)
        .placeholder("Total")
        .focus_selected(run.page.wants_row(&p.key, RowFocus::CorrectTotal))
        .name(format!("Initiative for {}", p.name))
        .on_change(on_value(cx, move |run, words: &str| {
            run.edit_total(index, words);
        }))
        .on_enter(on_run_plain(cx, set));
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

/// A heal before combat, such as a short rest.
fn heal_row(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let p = &run.state().participants[index];
    let key = &p.key;
    let id = |part: &str| ElementId::Name(format!("run-correct-heal{part}-{key}").into());
    let heal = {
        let key = key.clone();
        move |run: &mut Run| run.heal_in_setup(&key)
    };
    let field = kit::TextField::new(
        id(""),
        run.heal_fields.get(key).cloned().unwrap_or_default(),
    )
    .placeholder("Amount")
    .name(format!("Heal {} by", p.name))
    .focus(run.page.wants_row(key, RowFocus::Heal))
    .on_change(on_value(cx, {
        let key = key.clone();
        move |run, words: &str| {
            run.heal_fields.insert(key.clone(), words.to_owned());
        }
    }))
    .on_enter(on_run_plain(cx, heal.clone()))
    .on_escape(on_run_plain(cx, {
        let key = key.clone();
        move |run| {
            run.heal_fields.remove(&key);
        }
    }));
    let button = kit::Button::secondary(id("-button"), "Heal")
        .name(format!("Heal {}", p.name))
        .density(Density::Read)
        .blocked(run.setup_heal(key).err())
        .on_click(on_run(cx, heal));
    labelled("Heal")
        .child(run_field(field).w(px(72.0)))
        .child(button)
}

/// A short tag that matches a miniature. Empty words take it away.
fn tag_row(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let p = &run.state().participants[index];
    let key = &p.key;
    let id = |part: &str| ElementId::Name(format!("run-correct-tag{part}-{key}").into());
    let typed = run
        .tag_fields
        .get(key)
        .cloned()
        .unwrap_or_else(|| p.tag.clone());
    let unchanged = typed.trim() == p.tag;
    let set = {
        let key = key.clone();
        move |run: &mut Run| run.set_tag(&key)
    };
    let field = kit::TextField::new(id(""), typed)
        .placeholder("Red base")
        .name(format!("Tag for {}", p.name))
        .focus(run.page.wants_row(key, RowFocus::Tag))
        .on_change(on_value(cx, {
            let key = key.clone();
            move |run, words: &str| {
                run.tag_fields.insert(key.clone(), words.to_owned());
            }
        }))
        .on_enter(on_run_plain(cx, set.clone()))
        .on_escape(on_run_plain(cx, {
            let key = key.clone();
            move |run| {
                run.tag_fields.remove(&key);
            }
        }));
    let button = kit::Button::secondary(id("-button"), "Set tag")
        .name(format!("Set the tag for {}", p.name))
        .density(Density::Read)
        .blocked(unchanged.then_some("Type a new tag first."))
        .on_click(on_run(cx, set));
    labelled("Tag")
        .child(run_field(field).w(px(160.0)))
        .child(button)
}

fn note_row(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let p = &run.state().participants[index];
    let text = run.note_fields.get(&p.key).cloned().unwrap_or_default();
    let empty = text.trim().is_empty();
    let add = move |run: &mut Run| {
        let key = &run.state().participants[index].key;
        let note = run
            .note_fields
            .get(key)
            .filter(|note| !note.trim().is_empty());
        if let Some(note) = note.cloned().filter(|_| !run.ended()) {
            run.run_command(Command::Note(index, note));
        }
    };
    let id = ElementId::Name(format!("run-note-{}", p.key).into());
    let key = p.key.clone();
    let field = kit::TextField::new(id, text)
        .placeholder("What happened")
        .name("DM note")
        .focus(run.page.wants_row(&p.key, RowFocus::Note))
        .on_change(on_value(cx, move |run, words: &str| {
            run.note_fields.insert(key.clone(), words.to_owned());
        }))
        .on_enter(on_run_plain(cx, add));
    let button = kit::Button::secondary("run-add-note", "Add note")
        .density(Density::Read)
        .blocked(empty.then_some("Type a note first."))
        .on_click(on_run(cx, add));
    kit::h_flex()
        .gap(theme::XS)
        .child(run_field(field).flex_1())
        .child(button)
}

/// One value that may be unknown. A typed number is one step, on Enter or when the field loses
/// the keyboard.
struct Number {
    label: &'static str,
    id: String,
    value: Option<i64>,
    range: std::ops::RangeInclusive<i64>,
    signed: bool,
    can_clear: bool,
    locked: bool,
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
        // The other value is read at the press, after any step before it.
        let set = move |run: &mut Run, value| {
            let command = make(&run.state().participants[index], value);
            run.run_command(command);
        };
        let button = |words: &'static str, to: Option<i64>| {
            let set = set.clone();
            kit::Button::quiet(ElementId::Name(format!("{label}-{words}").into()), words)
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
        let id = ElementId::Name(self.id.into());
        let stepper = kit::Stepper::new(id, label, number, self.range)
            .well(self.well)
            .blocked(locked)
            .on_enter_or_leave(on_value(cx, move |run, to: &i64| set(run, Some(*to))));
        let stepper = if self.signed {
            stepper.signed()
        } else {
            stepper
        };
        row.child(run_field(stepper)).children(clear)
    }
}
