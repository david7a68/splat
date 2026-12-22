//! The roster's rows and their menus. A live row selects on click and adds a target on Ctrl+click.
use super::{measure, on_run, on_run_plain, on_value};
use crate::design::{hp_state, hp_word};
use crate::encounter_run::effect::Time;
use crate::encounter_run::rolling::RowMenu;
use crate::encounter_run::view::{self, RowClick};
use crate::encounter_run::{
    Command, Condition, FocusTarget, Panel, Participant, Phase, RowFocus, Run,
};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use theme::{Density, RunScale, Type, TypeExt, colors};

const TURN_BAR: Pixels = px(6.0);
/// A tight field for three characters.
pub(super) const INITIATIVE_FIELD: Pixels = px(48.0);
/// Keeps AC near the name on a wide monitor.
pub(super) const NAME_LIMIT: Pixels = px(theme::RUN_REGULAR.name * 24.0);
const NAME_LEFT: f32 = 58.0 + 12.0;
const LINE: Pixels = px(26.0);

pub(super) fn sync_status(state: SyncState) -> kit::Status {
    kit::Status::of(&view::sync_status(state))
}

fn named(words: String) -> ElementId {
    ElementId::Name(words.into())
}

fn number(value: Option<i64>) -> String {
    value.map_or_else(|| "—".to_owned(), |n| n.to_string())
}

/// A press on a row finds it by its key: an added creature moves the indexes.
fn on_row(
    cx: &Context<SplatRoot>,
    p: &Participant,
    act: impl Fn(&mut Run, usize) + 'static,
) -> super::OnClick {
    let key = p.key.clone();
    on_run(cx, move |run| {
        if let Some(index) = run.row_of(&key) {
            act(run, index);
        }
    })
}

/// The row under the control does not take the click too.
fn alone(act: super::OnClick) -> super::OnClick {
    Box::new(move |event, window, cx| {
        cx.stop_propagation();
        act(event, window, cx);
    })
}

/// A square for the party, a diamond for enemies, a circle for others.
fn side_mark(side: &str, size: f32) -> AnyElement {
    let c = colors().side;
    let size = px(size);
    match side {
        "party" => div().size(size).flex_none().bg(c.party).into_any_element(),
        "enemies" => {
            let color = c.enemies;
            gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let reach = bounds.size.width / 2.0 * 1.25;
                    let mut path = gpui::PathBuilder::fill();
                    path.move_to(gpui::point(center.x, center.y - reach));
                    path.line_to(gpui::point(center.x + reach, center.y));
                    path.line_to(gpui::point(center.x, center.y + reach));
                    path.line_to(gpui::point(center.x - reach, center.y));
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size(size)
            .flex_none()
            .into_any_element()
        }
        _ => div()
            .size(size)
            .flex_none()
            .rounded_full()
            .bg(c.other)
            .into_any_element(),
    }
}

/// The columns and the height that every row shares.
pub(super) struct Plan {
    pub(super) height: f32,
    scale: RunScale,
    aiming: bool,
    /// The states have a column. Without it they are a second line under the name.
    beside: bool,
    picture: f32,
    name: f32,
    ac: f32,
    perception: f32,
    hp: f32,
    states: f32,
}

impl Plan {
    pub(super) fn new(run: &Run, order: &[usize], width: f32, room: f32, window: &Window) -> Self {
        let count = order.len().max(1) as f32;
        let wide = width >= 760.0;
        let tight = 52.0 * count > room;
        let beside = wide || (tight && (width >= 560.0 || count >= 10.0));
        let (floor, top) = match (beside, wide) {
            (false, _) => (52.0, 52.0),
            (true, true) => (32.0, 68.0),
            (true, false) => (28.0, 52.0),
        };
        let height = ((room - 2.0) / count).clamp(floor, top);
        let scale = if wide && height >= 42.0 {
            theme::RUN_REGULAR
        } else {
            theme::RUN_COMPACT
        };
        let picture = if wide { 24.0 } else { 17.0 };
        let ac = if wide { 54.0 } else { 38.0 };
        let hp = match width {
            _ if wide => 164.0,
            610.0.. => 130.0,
            _ => 108.0,
        };
        let people = &run.state().participants;
        let aiming = order.iter().any(|&index| run.row_chance(index).is_some());
        let known = order
            .iter()
            .filter(|&&i| perception(&people[i]).is_some())
            .count();
        let narrow = beside && width < 560.0;
        let perception = if !aiming && (known == 0 || (narrow && known * 2 < order.len())) {
            0.0
        } else if wide {
            52.0
        } else {
            36.0
        };
        let free = width - NAME_LEFT - scale.name * 0.7 - picture - ac - perception - hp;
        let limit = f32::from(NAME_LIMIT);
        let name = if narrow {
            (free - 88.0).max(72.0)
        } else if beside {
            let need = order.iter().map(|&index| {
                let name = people[index].shown_name();
                f32::from(measure::width_at(window, Type::Name, px(scale.name), &name)).ceil() + 8.0
            });
            (free * 0.55)
                .min(free - 148.0)
                .max(need.fold(0.0, f32::max))
                .min(limit)
                .min(free - 128.0)
        } else {
            free.min(limit)
        };
        Self {
            height,
            scale,
            aiming,
            beside,
            picture,
            name,
            ac,
            perception,
            hp,
            states: if beside { (free - name).max(0.0) } else { 0.0 },
        }
    }

    fn slot(&self) -> f32 {
        self.scale.name * 0.7 + self.picture
    }

    pub(super) fn labels(&self, count: usize) -> gpui::Div {
        let label = |width: f32, words: String| {
            let words = kit::text::one_line(Type::Label, colors().muted, words);
            div()
                .w(px(width))
                .flex_none()
                .overflow_hidden()
                .child(words)
        };
        let names = if self.name < 128.0 {
            "NAME"
        } else {
            "PARTICIPANTS"
        };
        let (known, hint) = if self.aiming {
            ("HIT", "Chance to hit")
        } else {
            ("PP", "Passive Perception")
        };
        let states = if self.states < 100.0 {
            "STATES"
        } else {
            "CONDITIONS"
        };
        kit::h_flex()
            .flex_none()
            .h(LINE)
            .border_b(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .child(div().w(LINE))
            .child(label(NAME_LEFT + self.slot() - 26.0, "INIT".into()))
            .child(label(self.name, format!("{names} · {count}")))
            .child(label(self.ac, "AC".into()))
            .when(self.perception > 0.0, |row| {
                row.child(
                    label(self.perception, known.into())
                        .id("run-pp")
                        .with_tooltip(hint),
                )
            })
            .child(label(self.hp, "HP".into()))
            .when(self.beside, |row| {
                row.child(label(self.states, states.into()))
            })
    }

    /// The rows in view, with a view's height on each side.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rows(
        &self,
        root: &SplatRoot,
        run: &Run,
        order: &[usize],
        handle: &gpui::ScrollHandle,
        view: f32,
        live: bool,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let place = |at: usize| (at as f32 * self.height, (at + 1) as f32 * self.height);
        let places: Vec<_> = (0..order.len()).map(place).collect();
        kit::placed_rows(&places, handle, view, |at| {
            row(root, run, order[at], self, live, window, cx)
        })
    }
}

pub(super) fn perception(p: &Participant) -> Option<i64> {
    use crate::library::creature::{field, stat};
    stat(&p.definition, "passive_perception").or_else(|| {
        let senses = field(&p.definition, "senses_text")?;
        let (_, value) = senses.split_once("Passive Perception ")?;
        value.split([',', ';', ' ']).next()?.parse().ok()
    })
}

/// A shared readout for the roster and the selected participant. Selection alone is not a turn.
pub(super) fn life(p: &Participant, scale: RunScale, current: bool) -> gpui::Div {
    let c = colors();
    let state = hp_state(p.hp(), p.max_hp);
    let hp_type = if current || kit::hp::emphasize(state) {
        Type::NumeralLarge
    } else {
        Type::Numeral
    };
    let words = |value: Option<i64>| value.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let max = p.max_hp.filter(|n| *n > 0);
    let share = |n: i64| max.map_or(0.0, |max| (n as f32 / max as f32).clamp(0.0, 1.0));
    let base = px(scale.hp * 3.1);
    let bar = kit::h_flex()
        .w(base)
        .h(px(3.0))
        .bg(c.hp.track)
        .child(
            div()
                .h_full()
                .flex_none()
                .w(base * share(p.hp().unwrap_or_default()))
                .bg(kit::hp::hp_color(state)),
        )
        .when(p.temporary_hp > 0 && max.is_some(), |bar| {
            bar.child(
                div()
                    .h_full()
                    .flex_none()
                    .ml(theme::HAIRLINE_WIDTH)
                    .w((base * share(p.temporary_hp)).clamp(px(3.0), base / 2.0))
                    .bg(c.hp.temp),
            )
        });
    kit::v_flex()
        .flex_none()
        .child(
            kit::flex_row()
                .items_baseline()
                .child(
                    div()
                        .ty(hp_type)
                        .text_size(px(scale.hp))
                        .line_height(px(scale.hp))
                        .text_color(kit::hp::current_color(state))
                        .child(words(p.hp())),
                )
                .child(
                    div()
                        .ty(Type::Numeral)
                        .text_size(px(scale.hp_max))
                        .line_height(px(scale.hp))
                        .text_color(c.muted)
                        .child(crate::design::fraction("", words(p.max_hp))),
                )
                .when(p.temporary_hp > 0, |line| {
                    line.child(kit::hp::temp(p.temporary_hp, Type::Small).ml(theme::XS))
                }),
        )
        .child(bar)
}

/// What a press on a part of the states does.
#[derive(Clone, PartialEq)]
enum Act {
    None,
    Conflict,
    Conditions,
    More,
    Initiative,
    Changes,
    /// An official condition's rule in Lookup.
    Rule(String),
    /// The condition's place and name, which must still be there at the press.
    Effect(usize, String),
    ConcSave(Option<i64>),
}

struct Part {
    words: String,
    color: Hsla,
    act: Act,
    /// It follows the part before after a space, without a dot.
    joined: bool,
}

fn part(words: impl Into<String>, color: Hsla, act: Act) -> Part {
    let (words, joined) = (words.into(), false);
    Part {
        words,
        color,
        act,
        joined,
    }
}

/// The states that always show, the conditions (each a group), and the facts that go first.
fn states(run: &Run, index: usize) -> (Vec<Part>, Vec<Vec<Part>>, Vec<Part>) {
    let c = colors();
    let p = &run.state().participants[index];
    let sync = run.row_sync_word(index);
    let mut first = Vec::new();
    if !p.present {
        first.push(part(
            format!("{} Absent", icons::ABSENT),
            c.muted,
            Act::None,
        ));
    } else {
        if let Some((icon, word, color)) = hp_word(p.hp(), p.max_hp) {
            first.push(part(
                format!("{icon} {word}"),
                theme::color(color),
                Act::None,
            ));
        }
        if p.initiative.is_none() {
            first.push(part("No initiative", c.accent, Act::Initiative));
        }
    }
    if sync == Some(SyncState::Conflict) {
        let status = sync_status(SyncState::Conflict);
        first.push(part(status.word.to_string(), status.color, Act::Conflict));
    }
    let conc = c.participant.concentrating;
    if p.concentrates() {
        first.push(part(
            format!("{} Conc", icons::CONCENTRATING),
            conc,
            Act::None,
        ));
    }
    if let Some(dc) = run.conc_save_dc(index) {
        let words = if p.concentrates() {
            "save DC"
        } else {
            "Conc save DC"
        };
        first.push(part(
            format!("{words} {dc}"),
            conc,
            Act::ConcSave(run.conc_save_bonus(index)),
        ));
    }

    // Effects lead: one that is due on this turn, then a count that the DM can press.
    let turn = run.current() == Some(index);
    let unused = |condition: &Condition| {
        matches!(condition, Condition::Effect(effect) if effect.from.is_some()
            && matches!(effect.time, Time::Uses { left, uses } if left == uses))
    };
    let mut shown: Vec<(usize, &Condition)> = p.conditions.iter().enumerate().collect();
    shown.retain(|(_, condition)| run.state().phase != Phase::Running || !unused(condition));
    shown.sort_by_key(|(_, condition)| {
        let effect = condition.is_effect();
        (
            !effect,
            effect && turn && !condition.due(),
            effect && condition.count().is_none(),
        )
    });
    let conditions = shown
        .into_iter()
        .map(|(at, condition)| condition_parts(condition, at));

    let mut last = Vec::new();
    if !["party", "enemies"].contains(&p.side.as_str()) {
        last.push(part(
            crate::design::reader::human_label(&p.side),
            c.side.other,
            Act::None,
        ));
    }
    if p.npc_identity() {
        last.push(part(
            format!("as {}", p.definition.name),
            c.muted,
            Act::None,
        ));
    }
    if let Some(changes) = p.changes.as_ref().filter(|_| p.stat_changes()) {
        let list = changes.overrides.table_bonuses(&changes.base);
        let words = match list.as_slice() {
            [] => "Changed".to_owned(),
            [only] => only.clone(),
            more => crate::design::count(more.len(), "change", "changes"),
        };
        last.push(part(
            format!("{} {words}", icons::CHANGED),
            c.participant.changed,
            Act::Changes,
        ));
    }
    if p.loot_ready() {
        last.push(part(format!("{} Loot", icons::LOOT), c.accent, Act::None));
    }
    if let Some(sync) = sync.filter(|sync| *sync != SyncState::Conflict) {
        let status = sync_status(sync);
        last.push(part(
            format!("{} {}", status.icon, status.word),
            status.color,
            Act::None,
        ));
    }
    (first, conditions.collect(), last)
}

fn official(name: &str) -> bool {
    let base = name.split(" (").next().unwrap_or(name).trim();
    crate::encounter_run::effect::CONDITIONS
        .iter()
        .any(|(_, official)| official.eq_ignore_ascii_case(base))
}

/// A condition's name and its count, each its own target.
fn condition_parts(condition: &Condition, at: usize) -> Vec<Part> {
    let c = colors();
    let name = condition.name();
    let act = if official(name) {
        Act::Rule(name.to_owned())
    } else {
        Act::Conditions
    };
    let first_words = |words: &str| {
        let list: Vec<&str> = words.split_whitespace().collect();
        match list.get(..4) {
            Some(first) if list.len() > 4 => format!("{}…", first.join(" ")),
            _ => words.to_owned(),
        }
    };
    let color = c.participant.condition;
    let Some(count) = condition.count() else {
        return vec![part(first_words(&condition.words()), color, act)];
    };
    let effect = Act::Effect(at, name.to_owned());
    // `Bless 9`, but `Bless · last round`.
    let joined = count.starts_with(|c: char| c.is_ascii_digit())
        || !matches!(condition.time(), Some(Time::Rounds { .. }));
    let count = match condition.time() {
        Some(Time::Rounds { left: 0, .. }) => {
            part(format!("{} {count}", icons::WARN), c.result.warning, effect)
        }
        Some(Time::Recharge { spent: true, .. }) => {
            part(format!("{count} {}", icons::DICE), color, effect)
        }
        Some(Time::Uses { .. } | Time::Recharge { .. }) => part(count, color, effect),
        _ => part(count, color, Act::Conditions),
    };
    vec![
        part(first_words(name), color, act),
        Part { joined, ..count },
    ]
}

/// The states in `room`: the plain facts go first, then the last conditions fold to `N more`.
fn fitted(run: &Run, index: usize, room: Pixels, scale: RunScale, window: &Window) -> Vec<Part> {
    let (mut parts, mut conditions, mut last) = states(run, index);
    let size = px(scale.condition);
    let measure = |words: &str| measure::width_at(window, Type::Body, size, words);
    let dot = measure(" · ");
    let width = |parts: &mut dyn Iterator<Item = &Part>| {
        parts.fold(px(0.0), |sum, part| {
            let words = measure(&part.words);
            let words = if part.act == Act::None {
                words
            } else {
                words.max(theme::MIN_TARGET)
            };
            sum + words + dot
        }) - dot
    };
    let mut hidden = 0;
    let more = measure("9 more") + dot;
    loop {
        let all = parts.iter().chain(conditions.iter().flatten()).chain(&last);
        let used = width(&mut { all }) + if hidden > 0 { more } else { px(0.0) };
        if used <= room || (last.is_empty() && conditions.len() < 2) {
            break;
        }
        if last.pop().is_none() {
            conditions.pop();
            hidden += 1;
        }
    }
    parts.extend(conditions.into_iter().flatten());
    if hidden > 0 {
        let color = colors().participant.condition;
        parts.push(part(format!("{hidden} more"), color, Act::More));
    }
    parts.extend(last);
    parts
}

fn draw_states(
    p: &Participant,
    parts: Vec<Part>,
    scale: RunScale,
    live: bool,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let size = px(scale.condition);
    let mut line = kit::flex_row()
        .items_center()
        .h(theme::MIN_TARGET)
        .whitespace_nowrap()
        .min_w_0()
        .overflow_hidden();
    for (
        at,
        Part {
            words,
            color,
            act,
            joined,
        },
    ) in parts.into_iter().enumerate()
    {
        if at > 0 {
            let dot = if joined { "\u{a0}" } else { " ·\u{a0}" };
            line = line.child(
                kit::text(Type::Body, colors().muted, dot)
                    .text_size(size)
                    .flex_none(),
            );
        }
        if act == Act::Conflict {
            line = line.child(conflict(p, live, cx));
            continue;
        }
        let acts = live && act != Act::None;
        // The one part that can be too long for the row is a condition's own words.
        let gives = matches!(act, Act::Conditions | Act::Rule(_));
        let element = div()
            .id(named(format!("run-row-{}-part-{at}", p.key)))
            .ty(Type::Body)
            .text_size(size)
            .text_color(color)
            .when(gives, |el| el.min_w_0().truncate())
            .when(!gives, |el| el.flex_none())
            .when(acts, |el| el.underline())
            .child(words.clone());
        if !acts {
            line = line.child(kit::target(element, words));
            continue;
        }
        let name = act_name(p, &act, words);
        let element = kit::row_control(element)
            .min_h(theme::MIN_TARGET)
            .min_w(theme::MIN_TARGET)
            .line_height(theme::MIN_TARGET)
            .cursor_pointer()
            .on_click(press(p, act, cx))
            .with_tooltip(name.clone());
        line = line.child(kit::named_target(element, gpui::Role::Button, name));
    }
    line
}

/// A press on a state acts on its own row, and keeps the selection and the rolled damage.
fn press(
    p: &Participant,
    act: Act,
    cx: &Context<SplatRoot>,
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let key = p.key.clone();
    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, window, cx| {
        cx.stop_propagation();
        cx.notify();
        let Some(run) = root.app.encounters.run_mut() else {
            return;
        };
        let Some(index) = run.row_of(&key) else {
            return;
        };
        match &act {
            Act::Conditions | Act::More => run.conditions_for(index),
            Act::Changes => run.inspect_record(index, RowFocus::Changes),
            Act::Initiative => {
                run.open_initiative(index);
            }
            Act::Rule(name) => read_rule(root, index, name, window, cx),
            Act::Effect(at, name) => {
                let conditions = &run.state().participants[index].conditions;
                let condition = conditions
                    .get(*at)
                    .filter(|condition| condition.name() == name);
                match condition.and_then(Condition::time) {
                    // The menu has Refill: a press gives no use back.
                    Some(Time::Uses { left: 0, .. }) => {
                        kit::menu::open_popup(row_menu_id(&key), window, cx);
                    }
                    Some(Time::Uses { .. }) => run.run_command(Command::Spend(index, *at)),
                    Some(Time::Recharge { .. }) => run.run_command(Command::Recharge(index, *at)),
                    Some(_) => run.run_command(Command::RemoveCondition(index, *at)),
                    None => {}
                }
            }
            Act::ConcSave(Some(_)) => run.roll_conc_save(index),
            Act::ConcSave(None) => kit::menu::open_popup(row_menu_id(&key), window, cx),
            Act::None | Act::Conflict => {}
        }
    })
}

/// Lookup takes the keyboard, so Escape closes the rule before it clears the amount.
fn read_rule(
    root: &mut SplatRoot,
    index: usize,
    name: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(run) = root.app.encounters.run_mut() {
        if let Some(rule) = condition_rule(run, name) {
            run.page.wants_lookup = Some(rule);
            if let Some(handle) = &root.pages.lookup.panel_focus {
                window.focus(handle, cx);
            }
        } else {
            run.conditions_for(index);
        }
        cx.notify();
    }
}

fn condition_rule(run: &Run, name: &str) -> Option<crate::lookup::EntryFile> {
    let content = run.content.as_deref()?;
    content.entry_file(content.condition_rule(name)?)
}

fn act_name(p: &Participant, act: &Act, words: String) -> String {
    let who = p.shown_name();
    match act {
        Act::ConcSave(Some(bonus)) => {
            let bonus = crate::design::signed(*bonus);
            format!("Roll the concentration save of {who} ({bonus})")
        }
        Act::ConcSave(None) => format!("Record the concentration save of {who}"),
        Act::Initiative => format!("No initiative for {who}"),
        Act::Rule(name) => format!("Rule: {name}"),
        Act::More => format!("Read all conditions for {who}"),
        Act::Effect(at, name) => match p.conditions.get(*at).and_then(Condition::time) {
            Some(Time::Uses { left: 0, .. }) => {
                format!("No use of {name} of {who} is left: open its menu")
            }
            Some(Time::Uses { .. }) => format!("Spend one use of {name} of {who}"),
            Some(Time::Recharge {
                spent: true,
                recharge: [low, high],
            }) if low == high => {
                format!("Roll 1d6. {low} makes it ready")
            }
            Some(Time::Recharge {
                spent: true,
                recharge: [low, high],
            }) => {
                format!("Roll 1d6. {low}–{high} makes it ready")
            }
            Some(Time::Recharge { .. }) => format!("Mark {name} spent"),
            _ => format!("Remove {name}"),
        },
        Act::Conditions | Act::Changes | Act::None | Act::Conflict => words,
    }
}

/// Every fact of a row, for the accessibility tree.
fn row_name(run: &Run, index: usize) -> String {
    let p = &run.state().participants[index];
    let hp = crate::design::fraction(number(p.hp()), number(p.max_hp));
    let mut parts = vec![
        p.shown_name(),
        p.side.clone(),
        format!("HP {hp}"),
        format!("Temp {}", p.temporary_hp),
        format!("AC {}", number(p.armor_class)),
        format!("Initiative {}", number(p.initiative)),
    ];
    parts.extend(perception(p).map(|value| format!("Passive Perception {value}")));
    parts.extend(
        run.row_chance(index)
            .map(|chance| format!("{chance} to hit")),
    );
    let mut also = |on: bool, words: &str| {
        if on {
            parts.push(words.to_owned());
        }
    };
    also(run.current() == Some(index), "Current turn");
    also(
        run.current() != Some(index) && run.next_up() == Some(index),
        "Next up",
    );
    also(!p.present, "Absent");
    if let Some((_, word, _)) = hp_word(p.hp(), p.max_hp) {
        also(true, word);
    }
    also(p.concentrates(), "Concentrating");
    for condition in &p.conditions {
        also(true, &condition.words());
    }
    also(p.loot_ready(), "Loot");
    if let Some(sync) = run.row_sync_word(index) {
        also(true, &sync_status(sync).word);
    }
    parts.join(", ")
}

/// A target's damage mark: a check for full, `½` for half.
fn half_mark(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let half = run.takes_half(index);
    let action = if half {
        "Half damage, rounded down. Press for full damage"
    } else {
        "Press for half damage, rounded down"
    };
    let key_hint = if run.page.lookup_open { "" } else { " (H)" };
    let mark = div()
        .id(named(format!("run-row-{}-half", p.key)))
        .map(kit::row_control)
        .aria_toggled(half.into())
        .size(theme::MIN_TARGET)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .ty(Type::Heading)
        .text_color(c.accent)
        .map(|mark| {
            if half {
                mark.child("½")
            } else {
                mark.child(kit::icon(icons::OK, Type::Heading, c.accent))
            }
        })
        .on_click(alone(on_row(cx, p, |run, index| {
            let key = run.state().participants[index].key.clone();
            run.toggle_half(&key);
        })))
        .with_tooltip(format!("{action}{key_hint}."));
    let name = format!("Half damage for {}", p.name);
    kit::named_target(mark, gpui::Role::CheckBox, name).into_any_element()
}

/// The initiative with the turn's mark, or its field while the DM changes it.
fn initiative(
    run: &Run,
    index: usize,
    plan: &Plan,
    live: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let current = live && run.current() == Some(index);
    let place = div().relative().w(INITIATIVE_FIELD).h(LINE).flex_none();
    if live && run.page.live_initiative == Some(index) {
        let field = kit::TextField::new(
            named(format!("run-live-initiative-{}", p.key)),
            run.total_text(index),
        )
        .name(format!("Initiative for {}", p.name))
        .tight()
        .focus_selected(run.page.wants_row(&p.key, RowFocus::InlineTotal))
        .on_change(on_value(cx, move |run, words: &str| {
            run.edit_total(index, words)
        }))
        .on_enter(on_run_plain(cx, move |run| run.submit_total(index)))
        .on_escape(on_run_plain(cx, move |run| run.cancel_total(index)))
        .on_blur(on_run_plain(cx, move |run| run.leave_total(index)));
        let top = (LINE - Density::Read.control()) / 2.0;
        let field = super::run_field(field)
            .absolute()
            .left_0()
            .top(top)
            .w_full();
        return place.child(field).into_any_element();
    }
    let mark = |icon, color| kit::icon(icon, Type::Strong, color);
    let mark = if current {
        Some(mark(icons::MAJOR_EVENT, c.turn.current))
    } else if live && run.next_up() == Some(index) {
        Some(mark(icons::NEXT, c.turn.next))
    } else {
        None
    };
    let total = kit::text(
        Type::Numeral,
        if current { c.turn.current } else { c.muted },
        number(p.initiative),
    )
    .text_size(px(plan.scale.stat));
    let column = place
        .id(named(format!("run-row-{}-initiative", p.key)))
        .flex()
        .items_center()
        .justify_end()
        .gap(theme::XS)
        .children(mark)
        .child(total);
    let column = kit::target(column, format!("Initiative of {}", p.name));
    let several = run.is_target(index) && !run.page.also.is_empty();
    if !live || run.state().phase != Phase::Running || several {
        return column.into_any_element();
    }
    let column = kit::row_control(column)
        .cursor_pointer()
        .on_click(alone(on_row(cx, p, |run, index| {
            run.open_initiative(index);
        })))
        .with_tooltip("Change initiative");
    let name = format!("Change initiative for {}", p.name);
    kit::named_target(column, gpui::Role::Button, name).into_any_element()
}

/// Between the initiative and the name: the half mark of a target, the menu of a selected or
/// acting row, or the side's mark and the picture.
fn identity(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    plan: &Plan,
    live: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let p = &run.state().participants[index];
    let slot = kit::h_flex().w(px(plan.slot())).h(LINE).flex_none();
    let selected = live && run.is_target(index);
    if selected && run.can_toggle_half(index) {
        return slot
            .justify_center()
            .child(half_mark(run, index, cx))
            .into_any_element();
    }
    let armed = run.armed().filter(|armed| live && armed.actor == index);
    if (selected || armed.is_some()) && run.page.live_initiative != Some(index) {
        let opener = row_menu_id(&p.key);
        let id = named(format!("run-row-more-{}", p.key));
        let shown = p.shown_name();
        let button = match armed {
            Some(armed) => {
                let action = crate::rolls::link_label(&armed.link);
                let label = format!("Acting: {shown} · {action}");
                let spell = run.save_caster().is_some();
                let key = if run.key_row() == index {
                    " (Shift+F10)"
                } else {
                    ""
                };
                let icon = if spell { icons::SPELL } else { icons::ATTACK };
                kit::IconButton::new(id, icon, label.clone())
                    .hint(format!("{label}. More actions{key}"))
            }
            None => kit::IconButton::more(id, &shown),
        };
        let button = button
            .row_menu(&opener, window, cx)
            .on_click(move |_, window, cx| {
                kit::menu::open_popup(opener.clone(), window, cx);
                cx.stop_propagation();
            });
        let slot = slot.map(kit::row_control).justify_center();
        return slot.child(button).into_any_element();
    }
    let art = run.row_art(&root.ctx, p);
    let size = px(plan
        .picture
        .min(plan.height - 4.0)
        .max(16.0)
        .min(plan.picture));
    let picture =
        kit::portrait(art.as_deref(), &p.name, size).when(!p.present, |circle| circle.opacity(0.5));
    let side = div()
        .w(px(plan.scale.name * 0.7))
        .child(side_mark(&p.side, plan.scale.name * 0.55));
    slot.child(kit::target(side, format!("Side mark of {}", p.name)))
        .child(picture)
        .into_any_element()
}

/// The decision and total of a save that waits for damage, then the damage or the defence.
fn row_result(run: &Run, index: usize) -> Option<String> {
    if run.page.live_initiative == Some(index) && Run::invalid_total(&run.total_text(index)) {
        return Some("Enter a whole number.".into());
    }
    if run.row_chance(index).is_some() {
        return None;
    }
    run.row_badge(index).or_else(|| run.save_outcome(index))
}

fn badge(run: &Run, index: usize, words: String) -> impl IntoElement {
    let p = &run.state().participants[index];
    let line = kit::text::one_line(Type::Small, colors().accent, words.clone());
    let (name, hover) = match run.row_badge_detail(index) {
        Some(detail) => (detail.clone(), format!("{words}\n{detail}")),
        None => (format!("{} · {words}", p.shown_name()), words),
    };
    let badge = super::cut(named(format!("run-row-roll-{}", p.key)), line, hover);
    kit::named_target(badge, gpui::Role::Label, name)
}

fn row(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    plan: &Plan,
    live: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let scale = plan.scale;
    let current = live && run.current() == Some(index);
    let selected = live && run.is_target(index);
    let shown = p.shown_name();
    let face = if current { Type::Name } else { Type::Body };
    let color = if current {
        c.turn.current
    } else if selected {
        c.accent
    } else if p.present {
        c.text
    } else {
        c.participant.absent
    };
    let words = measure::fit_name_at(
        window,
        face,
        px(scale.name),
        &shown,
        px(plan.name) - theme::S,
    );
    let name = kit::text::one_line(face, color, words)
        .text_size(px(scale.name))
        .line_height(px(scale.name * 1.25));
    let name = div()
        .w(px(plan.name))
        .flex_none()
        .child(kit::target(name, format!("Name of {shown}")));
    let cell = |width: f32, words| {
        let words = kit::text(Type::Numeral, c.muted, words);
        div().flex_none().w(px(width)).child(words)
    };
    let known = if plan.aiming {
        let words = run.row_chance(index).unwrap_or_else(|| "—".to_owned());
        let chance = kit::text(Type::Small, c.accent, words.clone());
        let chance = kit::target(chance, format!("{shown} · {words} to hit"));
        div().flex_none().w(px(plan.perception)).child(chance)
    } else {
        cell(plan.perception, number(perception(p)))
    };
    let first = kit::h_flex()
        .h(LINE)
        .pl(TURN_BAR + theme::XS)
        .child(initiative(run, index, plan, live, cx))
        .child(div().w(px(6.0)).flex_none())
        .child(identity(root, run, index, plan, live, window, cx))
        .child(div().w(px(6.0)).flex_none())
        .child(name)
        .child(cell(plan.ac, number(p.armor_class)))
        .when(plan.perception > 0.0, |row| row.child(known))
        .child(
            div()
                .w(px(plan.hp))
                .flex_none()
                .child(life(p, scale, current)),
        );

    let result = row_result(run, index);
    let stacked = plan.beside && plan.height >= 52.0;
    let room = if plan.beside {
        plan.states
    } else {
        plan.name + plan.ac + plan.perception + plan.hp
    };
    let room = px(room) - theme::S;
    let taken = result
        .as_ref()
        .filter(|_| !stacked)
        .map_or(px(0.0), |words| {
            (theme::S + measure::width(window, Type::Small, words)).min(room * 0.5)
        });
    let parts = fitted(run, index, room - taken, scale, window);
    let has_states = !parts.is_empty();
    let states = has_states.then(|| draw_states(p, parts, scale, live, cx));
    let result = result.map(|words| badge(run, index, words));
    let states = if stacked {
        kit::v_flex().children(states).children(result)
    } else {
        let result = result.map(|badge| {
            div()
                .min_w(taken.max(px(0.0)) - theme::S)
                .flex_1()
                .child(badge)
        });
        kit::h_flex()
            .gap(theme::S)
            .h(theme::MIN_TARGET)
            .children(states)
            .children(result)
    };
    let states = states.w(room).overflow_hidden();
    let body = if plan.beside {
        kit::h_flex().size_full().child(first).child(states)
    } else {
        let left = px(NAME_LEFT + plan.slot());
        let states = div().pl(left).child(states);
        kit::v_flex()
            .size_full()
            .justify_center()
            .child(first)
            .child(states)
    };

    let mut facts: Vec<String> = p.conditions.iter().map(Condition::words).collect();
    facts.extend(
        run.conc_save_dc(index)
            .map(|dc| format!("Conc save DC {dc}")),
    );
    let mut hover = vec![shown, p.side.clone(), facts.join(" · ")];
    if live {
        hover.push(run.row_click_words(index).to_owned());
    }
    hover.retain(|line| !line.is_empty());
    let row = div()
        .id(named(format!("run-row-{}", p.key)))
        .relative()
        .w_full()
        .h(px(plan.height))
        .flex_none()
        .when(selected && !current, kit::selected_look)
        .when(live && !selected && !current, |row| {
            row.hover(|s| s.bg(c.hover))
        })
        .when(current, |row| {
            let bar = div().absolute().left_0().top_0().w(TURN_BAR).h_full();
            row.bg(c.current_row).child(bar.bg(c.turn.current))
        })
        .when(selected && current, |row| {
            row.child(kit::selected_mark().left(TURN_BAR + theme::XS / 2.0))
        })
        .child(body)
        .when(live && run.keyboard_mark() == Some(index), |row| {
            let ring = div()
                .absolute()
                .inset(theme::XS / 2.0)
                .border(theme::FOCUS_WIDTH)
                .border_color(c.focus)
                .rounded(theme::RADIUS_CONTROL);
            row.child(kit::target(ring, format!("Keyboard on {}", p.name)))
        })
        .with_tooltip(hover.join("\n"));
    let row = kit::named_target(row, gpui::Role::Group, row_name(run, index));
    if !live {
        return row.into_any_element();
    }
    let key = p.key.clone();
    let menu_id = row_menu_id(&p.key);
    let opener = menu_id.clone();
    let row = row
        .cursor_pointer()
        .aria_selected(selected)
        .on_click(
            cx.listener(move |root: &mut SplatRoot, event: &ClickEvent, _, cx| {
                let Some(run) = root.app.encounters.run_mut() else {
                    return;
                };
                let Some(index) = run.row_of(&key) else {
                    return;
                };
                let modifiers = event.modifiers();
                let click = if modifiers.secondary(cx) {
                    RowClick::Ctrl
                } else if modifiers.shift {
                    RowClick::Shift
                } else {
                    RowClick::Plain
                };
                run.row_click(index, click);
                if run.page.panel == Panel::Conditions {
                    run.page.focus = Some(FocusTarget::Roster);
                }
                cx.notify();
            }),
        )
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            kit::menu::open_popup(opener.clone(), window, cx);
        });
    let menu = row_menu(&menu_id, run, index, window, cx);
    kit::v_flex()
        .w_full()
        .flex_none()
        .relative()
        .child(kit::layer::body_height_start(theme::M))
        .child(kit::target(row, p.name.clone()))
        .children(menu)
        .child(kit::layer::room_end())
        .into_any_element()
}

/// Review this conflict without a target on the row underneath.
fn conflict(p: &Participant, live: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let status = sync_status(SyncState::Conflict);
    if !live {
        return kit::status(&status).into_any_element();
    }
    let key = p.key.clone();
    let name = format!("Review conflict for {}", p.shown_name());
    let link = kit::status_link(named(format!("run-conflict-{key}")), status)
        .hint(name.clone())
        .on_click(cx.listener(move |root, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            super::review_conflict(root, Some(&key));
            cx.notify();
        }));
    kit::target(kit::row_control(div()).flex_none().child(link), name).into_any_element()
}

/// The right-click, Shift+F10 and a question all open this menu.
pub(super) fn row_menu_id(key: &str) -> ElementId {
    named(format!("run-row-menu-{key}"))
}

fn row_menu(
    id: &ElementId,
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !kit::menu::is_open(id, window, cx) {
        return None;
    }
    let p = &run.state().participants[index];
    let key = p.key.as_str();
    let name = p.shown_name();
    let mut menu =
        kit::LayerMenu::new(id.clone()).height_limit(window.viewport_size().height * 0.75);
    let sections = match run.row_menu(index) {
        RowMenu::Question(question, choices) => {
            let question = div()
                .px(theme::S)
                .py(theme::XS)
                .max_w(px(320.0))
                .child(kit::body_text(question));
            menu = menu.top(question);
            for (words, action) in choices {
                let item = kit::MenuItem::keyed(format!("{key}:{words}"), words);
                menu = menu.item(item.on_click(on_run(cx, move |run| action.press(run))));
            }
            return Some(menu.on_row().into_any_element());
        }
        RowMenu::Sections(sections) => sections,
    };
    // The heading of a counter already names the participant.
    let counters = sections
        .last()
        .and_then(|(_, items)| items.first())
        .is_some_and(|(_, action)| action.is_counter());
    for (heading, items) in sections {
        for (at, (words, action)) in items.into_iter().enumerate() {
            let spoken = action.spoken(&name, &heading, &words);
            let mut item = kit::MenuItem::keyed(format!("{key}:{heading}:{at}:{words}"), words);
            if let Some(spoken) = spoken {
                item = item.accessible_name(spoken);
            }
            if at == 0 {
                item = item.heading_before(heading.clone());
            }
            menu = menu.item(item.on_click(on_run(cx, move |run| action.press(run))));
        }
    }
    let conditions = kit::MenuItem::new("Conditions");
    let conditions = if counters {
        conditions.rule_before()
    } else {
        conditions.heading_before(name)
    };
    let (presence, hint) = view::presence_action(p.present);
    let (present, on) = (p.present, p.concentrates());
    let mark = if on {
        "Clear concentration"
    } else {
        "Mark concentration"
    };
    let inspect = |field| on_row(cx, p, move |run, index| run.inspect_record(index, field));
    menu = menu
        .item(
            conditions
                .key("C")
                .on_click(on_row(cx, p, Run::conditions_for)),
        )
        .item(kit::MenuItem::new("Correct").on_click(inspect(RowFocus::CorrectTotal)))
        .item(kit::MenuItem::new("Tag").on_click(inspect(RowFocus::Tag)))
        .item(
            kit::MenuItem::new(mark)
                .key("Shift+C")
                .on_click(on_row(cx, p, move |run, index| {
                    run.run_command(Command::Concentration(index, !on))
                })),
        )
        .item(
            kit::MenuItem::new(presence)
                .key("Shift+A")
                .detail(hint)
                .on_click(on_row(cx, p, move |run, index| {
                    run.run_command(Command::Presence(index, !present))
                })),
        );
    for condition in &p.conditions {
        let name = condition.name().to_owned();
        if condition_rule(run, &name).is_none() {
            continue;
        }
        let key = p.key.clone();
        let item = kit::MenuItem::new(format!("Read {name}"));
        menu = menu.item(
            item.on_click(cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                if let Some(index) = root.app.encounters.run().and_then(|run| run.row_of(&key)) {
                    read_rule(root, index, &name, window, cx);
                }
            })),
        );
    }
    Some(menu.on_row().into_any_element())
}
