//! The roster's rows: the initiative and the turn
//! mark, the side's shape, the picture, the name over its conditions, AC, temporary HP, the HP
//! readout and bar, and the HP word and sync state. A live row selects on click, adds a target
//! on Ctrl+click, opens its initiative on a click of the number, and offers its menu on a
//! right-click; the ended view's rows only show.
use super::measure;
use super::on_run;
use crate::design::{hp_state, hp_word};
use crate::encounter_run::effect::Time;
use crate::encounter_run::rolling::{RowAction, RowMenu, ShownRow};
use crate::encounter_run::view::{self, RowColumns};
use crate::encounter_run::{Command, Condition, FocusTarget, Participant, Phase, RowFocus, Run};
use crate::gui::kit::WithTooltip;
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use theme::{Density, RunScale, Type, TypeExt, TypeFace, colors};

/// The current turn's bar at a row's left edge.
const TURN_BAR: gpui::Pixels = gpui::px(6.0);

/// An initiative field's width (`L` × 3): a whole total of three characters (`-12`) with the caret,
/// inside a tight field's padding (`kit::TextField::tight`).
pub(super) const INITIATIVE_FIELD: Pixels = px(48.0);

/// Keep AC near the name on a wide monitor, at the same edge throughout the fight.
pub(super) const NAME_LIMIT: Pixels = px(theme::RUN_REGULAR.name * 24.0);

/// A row's place in the turn order.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum TurnMark {
    Current,
    Next,
    None,
}

impl TurnMark {
    pub(super) fn of(index: usize, current: Option<usize>, next_up: Option<usize>) -> Self {
        if current == Some(index) {
            Self::Current
        } else if next_up == Some(index) {
            Self::Next
        } else {
            Self::None
        }
    }
}

/// How a row is used: live (it acts), or shown in the ended view's final state.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Use {
    Live,
    Final,
}

/// The sync state's status (`view::sync_status`).
pub(super) fn sync_status(state: SyncState) -> kit::Status {
    super::status(&crate::encounter_run::view::sync_status(state))
}

/// The side's shape: a square for the party, a diamond for enemies, a circle for others. The
/// dock and tooltip give the word.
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

/// How many of a row's changed-stat bonuses its second line shows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Bonuses {
    All,
    One,
    None,
}

/// What a press on a part of the second line does.
#[derive(Clone, PartialEq, Debug)]
enum Act {
    None,
    Conflict,
    /// A single condition or a group folded into its count.
    Conditions,
    More,
    /// `No initiative`: the initiative field.
    Initiative,
    /// The count of the changes: the stat block, where they are.
    Changes,
    /// An official condition's name: its rule in Lookup, beside the run.
    Rule(String),
    /// An effect's count: spend a use, mark it spent or roll its recharge, or remove it when
    /// its time is up. Its place in the row's conditions, and its name, which must still be
    /// there at the press.
    Effect(EffectAct, usize, String),
    /// A pending concentration save's DC, with the bonus the run rolls it with: roll it
    /// (`Run::roll_conc_save`), or with no bonus open the row's menu to record it.
    ConcSave(Option<i64>),
}

/// What a press on an effect's count does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum EffectAct {
    /// `Legendary actions 2 of 3`: one use (at 0, every use back).
    Spend,
    /// `Fire Breath ready`: mark it spent; `spent`: roll 1d6 for it.
    Recharge,
    /// `time is up`: the effect goes.
    Remove,
}

/// One part of the second line: its words, colour and press.
#[derive(Clone, Debug)]
struct Part {
    words: String,
    color: Hsla,
    act: Act,
    /// `No initiative` is underlined even in setup.
    underline: bool,
    /// A state word at the mark's size (a sync state that opens the line).
    mark: bool,
    /// It follows the part before after a space, not ` · `: an effect's count after its name.
    joined: bool,
}

/// A row's second line as it fits.
#[derive(Clone, Debug, Default)]
struct Line {
    parts: Vec<Part>,
    /// A tall conditions column can wrap at a whole fact before folding anything.
    wrap: Option<usize>,
    /// The line takes the small type at the mark's size to stay on one line.
    small: bool,
    /// The roll words take a line of their own under it.
    badge_below: bool,
    /// The line's width as drawn, where the roll words start after it.
    used: f32,
}

/// The whole roster's fit for one frame: its scale, columns, each row's layout (in order), and
/// whether it is longer than its room.
#[derive(Clone)]
pub(super) struct Plan {
    pub(super) scale: RunScale,
    columns: RowColumns,
    aiming: bool,
    // Geometry belongs to the whole list. Adding words to a row cannot change its height.
    height: f32,
    line_y: f32,
    beside: bool,
    rows: Vec<Line>,
    /// The list's room, as the scale was chosen for it.
    pub(super) room: f32,
    /// Too tall even at its tightest: it scrolls, with the line that says what is out of view.
    pub(super) overflow: bool,
}

impl Plan {
    /// With states below the name, an automatic reveal must start at a name.
    pub(super) fn stacked_pitch(&self) -> Option<f32> {
        (self.overflow && !self.beside).then_some(self.height)
    }

    /// Each row's top and bottom in the list, with its participant.
    pub(super) fn spans(&self, order: &[usize]) -> Vec<(f32, f32, usize)> {
        order
            .iter()
            .enumerate()
            .map(|(at, &index)| {
                (
                    at as f32 * self.height,
                    (at + 1) as f32 * self.height,
                    index,
                )
            })
            .collect()
    }
}

/// The room kept free under the live roster's rows for a message of up to two lines: its two
/// Body lines, its margin (`XS`) and the `S` above it, and never less than 44 px.
fn kept_for_message() -> f32 {
    f32::from(Type::Body.line_px() * 2.0 + theme::S + theme::XS).max(44.0)
}

/// How a list uses room it does not need.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Spare {
    /// The live roster: spare room goes to the rows, so no gap opens under the list, less the
    /// room a message of up to two lines under it needs (R6, FK1). `lent` is what a message under
    /// the list takes now: the rows are fitted as if it were free, so a message that comes or goes
    /// moves no row while the rows fit.
    ToRows { lent: f32 },
    /// Results have no temporary notice below the rows. Loot follows the last row.
    Keep,
}

/// The last plan and the hash of what it was fitted from (`plan_key`): a frame whose rows,
/// room and width did not change takes it, and no row's words are measured again.
#[derive(Default)]
pub(super) struct PlanCache(Option<(u64, Plan)>);

/// A target row's damage mark: a check for full, or `½` for half.
/// It acts on the mark only: the row under it must not also take the click, which would
/// select the row and clear every target and half. It takes the side mark's and the picture's
/// slot in the row (`row`), never a place over the initiative.
fn half_mark(
    run: &Run,
    index: usize,
    selected: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    if !selected || !run.can_toggle_half(index) {
        return None;
    }
    let c = colors();
    let p = &run.state().participants[index];
    let half = run.takes_half(index);
    let action = if half {
        "Half damage, rounded down. Press for full damage"
    } else {
        "Press for half damage, rounded down"
    };
    let key_hint = if run.page.lookup_open() { "" } else { " (H)" };
    let key = p.key.clone();
    Some(
        kit::named_target(
            div()
                .id(ElementId::Name(format!("run-row-{}-half", p.key).into()))
                .map(kit::row_control)
                .aria_toggled(half.into())
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .ty(Type::Heading)
                .text_color(c.accent)
                .child(if half {
                    div().child("½")
                } else {
                    kit::icon(icons::OK, Type::Heading, c.accent)
                })
                .on_click(
                    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(run) = root.app.encounters.run_mut() {
                            run.toggle_half(&key);
                        }
                        cx.notify();
                    }),
                )
                .with_tooltip(format!("{action}{key_hint}.")),
            gpui::Role::CheckBox,
            format!("Half damage for {}", p.name),
        )
        .into_any_element(),
    )
}

#[cfg(test)]
thread_local! {
    /// How many plans were fitted, counted in `plan` itself (a test of the cache).
    pub(super) static PLANS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `plan`, or the cached one when nothing it reads changed.
pub(super) fn plan_cached(
    cache: &mut PlanCache,
    run: &Run,
    order: &[usize],
    width: f32,
    room: f32,
    spare: Spare,
    window: &Window,
) -> Plan {
    let key = plan_key(run, order, width, room, spare);
    if let Some((kept, plan)) = &cache.0
        && *kept == key
    {
        return plan.clone();
    }
    let plan = plan(run, order, width, room, spare, window);
    cache.0 = Some((key, plan.clone()));
    plan
}

/// Every fact a plan is fitted from, hashed: the room, the order and the turn, and each row's
/// words and marks as `parts`, `fit_line` and `live_plan` read them.
fn plan_key(run: &Run, order: &[usize], width: f32, room: f32, spare: Spare) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    width.to_bits().hash(&mut hash);
    room.to_bits().hash(&mut hash);
    match spare {
        Spare::ToRows { lent } => (1_u8, lent.to_bits()).hash(&mut hash),
        Spare::Keep => 0_u8.hash(&mut hash),
    }
    order.hash(&mut hash);
    run.current().hash(&mut hash);
    for (index, p) in run.state().participants.iter().enumerate() {
        p.name.hash(&mut hash);
        p.tag.hash(&mut hash);
        p.side.hash(&mut hash);
        p.present.hash(&mut hash);
        p.initiative.is_some().hash(&mut hash);
        perception(p).is_some().hash(&mut hash);
        p.concentrates().hash(&mut hash);
        (p.hp(), p.max_hp).hash(&mut hash);
        p.conditions.hash(&mut hash);
        p.npc_identity().hash(&mut hash);
        p.definition.name.hash(&mut hash);
        p.loot_ready().hash(&mut hash);
        p.changes
            .as_ref()
            .filter(|_| p.stat_changes())
            .map(|changes| changes.overrides.table_bonuses(&changes.base))
            .hash(&mut hash);
        run.row_sync_word(index).hash(&mut hash);
        run.row_chance(index).hash(&mut hash);
        row_result(run, index).hash(&mut hash);
        run.conc_save_dc(index).hash(&mut hash);
    }
    hash.finish()
}

/// The run's list of rows in `width` (inside the scroll column's lane) and `room`: its scale, then each row
/// laid out in the measured columns; spare room goes to the rows (`Spare`); a list that needs the
/// height compresses, then summarises, and the rest scrolls under a line that counts it.
pub(super) fn plan(
    run: &Run,
    order: &[usize],
    width: f32,
    room: f32,
    spare: Spare,
    window: &Window,
) -> Plan {
    // Counted where the fit runs, so a caller that fits without the cache is seen too.
    #[cfg(test)]
    PLANS_MADE.with(|made| made.set(made.get() + 1));
    let lent = match spare {
        Spare::ToRows { lent } => lent,
        Spare::Keep => 0.0,
    };
    live_plan(run, order, width, room, lent, window)
}

/// The roster and its labels share one set of edges. The available room decides where all
/// conditions go. A change of HP, an attack or a result cannot move the next target.
fn live_plan(
    run: &Run,
    order: &[usize],
    width: f32,
    room: f32,
    lent: f32,
    window: &Window,
) -> Plan {
    let count = order.len().max(1) as f32;
    let wide = width >= 760.0;
    // A narrow roster that needs ten or more rows shares a compact state
    // column when the two-line rows would scroll.
    let crowded = width < 560.0 && count >= 10.0 && 52.0 * count > room + lent;
    // If all rows have room for two lines, use the full width under the
    // name until there is space for a wide conditions column.
    let beside = wide || crowded || (width >= 560.0 && 52.0 * count + 2.0 > room + lent);
    let floor = if !beside {
        52.0
    } else if wide {
        32.0
    } else {
        28.0
    };
    let available = room + lent;
    let pitch = ((available - 2.0) / count).clamp(floor, if wide { 68.0 } else { 52.0 });
    let scale = if wide && pitch >= 42.0 {
        theme::RUN_REGULAR
    } else {
        theme::RUN_COMPACT
    };
    let initiative_right = 58.0;
    let gap = 6.0;
    let picture = if wide { 24.0 } else { 17.0 };
    let name_left = initiative_right + gap + scale.name * 0.7 + picture + view::PICTURE_GAP;
    let ac_width = if wide { 54.0 } else { 38.0 };
    let aiming = order.iter().any(|&index| run.row_chance(index).is_some());
    let known = order
        .iter()
        .filter(|&&index| perception(&run.state().participants[index]).is_some())
        .count();
    // Only the dense plan trades an incomplete column for readable names.
    // The row's full description still gives every known perception value.
    let temp_width = if !aiming && (known == 0 || (crowded && known * 2 < order.len())) {
        0.0
    } else if wide {
        52.0
    } else {
        36.0
    };
    let hp_width = if wide {
        164.0
    } else if width < 610.0 {
        108.0
    } else {
        130.0
    };
    let free = width - name_left - ac_width - temp_width - hp_width;
    let name_width = if crowded {
        (free - 88.0).max(72.0)
    } else if beside {
        // Keep a condition, its duration and the remaining count visible.
        // Only an actual name or tag can borrow the last 20 px of that room.
        // Reserve the turn's heavier name for everyone so the columns never move on Next turn.
        let need = order
            .iter()
            .map(|&index| {
                let name = run.state().participants[index].shown_name();
                f32::from(measure::width_at(
                    window,
                    Type::Name,
                    Some(px(scale.name)),
                    &name,
                ))
                .ceil()
                    + 8.0
            })
            .fold(0.0, f32::max);
        (free * 0.55)
            .min(free - 148.0)
            .max(need)
            .min(f32::from(NAME_LIMIT))
            .min(free - 128.0)
    } else {
        free.min(f32::from(NAME_LIMIT))
    };
    let ac_right = name_left + name_width + ac_width;
    let temp_right = ac_right + temp_width;
    let hp_right = temp_right + hp_width;
    let state_width = if beside {
        (width - hp_right).max(0.)
    } else {
        0.0
    };
    let columns = RowColumns {
        initiative_right,
        gap,
        picture,
        name_left,
        name_width,
        ac_width,
        temp_width,
        hp_width,
        state_width,
        inline_state: true,
        ac_right,
        temp_right,
        hp_right,
        bar_inset: width - temp_right,
    };
    let reserve = if floor * count + kept_for_message() <= available {
        kept_for_message()
    } else {
        0.0
    };
    let height = ((room.min(available - reserve) - 2.0) / count).clamp(floor, pitch);
    let rows = order
        .iter()
        .map(|&index| {
            fit_line(
                run,
                index,
                scale,
                &columns,
                window,
                beside && height >= 52.0,
            )
        })
        .collect();
    let overflow = height * order.len() as f32 > room;
    Plan {
        scale,
        columns,
        height,
        line_y: if beside {
            height / 2.0
        } else {
            (height - 24.0) / 2.0
        },
        beside,
        aiming,
        rows,
        room,
        overflow,
    }
}

pub(super) fn labels(plan: &Plan, count: usize) -> gpui::Div {
    let c = &plan.columns;
    let label = |width, words: String| {
        div()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .child(kit::text::one_line(Type::Label, colors().muted, words))
    };
    kit::h_flex()
        .flex_none()
        .h(px(26.0))
        .border_b(theme::HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .child(div().w(px(26.0)))
        .child(label(c.name_left - 26.0, "INIT".into()))
        .child(label(
            c.name_width,
            if c.name_width < 128.0 {
                format!("NAME · {count}")
            } else {
                format!("PARTICIPANTS · {count}")
            },
        ))
        .child(label(c.ac_width, "AC".into()))
        .when(c.temp_width > 0., |row| {
            row.child(
                label(c.temp_width, if plan.aiming { "HIT" } else { "PP" }.into())
                    .id("run-pp")
                    .with_tooltip(if plan.aiming {
                        "Chance to hit"
                    } else {
                        "Passive Perception"
                    }),
            )
        })
        .child(label(c.hp_width, "HP".into()))
        .when(c.state_width > 0., |row| {
            row.child(label(
                c.state_width,
                if c.state_width < 100.0 {
                    "STATES"
                } else {
                    "CONDITIONS"
                }
                .into(),
            ))
        })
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

/// The parts of a row's second line, showing `conditions` of its conditions and its changes as
/// `bonuses` says, in this order: the state words when they have no column, Absent, No
/// initiative, Conc, the conditions and the count of the rest, the side, `as <stat block>`, the
/// changes, Loot, the sync state when it has no column, and the save DC.
fn parts(
    run: &Run,
    index: usize,
    inline: bool,
    order: &[usize],
    conditions: usize,
    bonuses: Bonuses,
    short: Option<&str>,
) -> Vec<Part> {
    let c = colors();
    let p = &run.state().participants[index];
    let part = |words: String, color: Hsla, act: Act| Part {
        words,
        color,
        act,
        underline: false,
        mark: false,
        joined: false,
    };
    let mut parts = Vec::new();
    // Attendance takes precedence over a health word. HP stays in its column.
    if inline
        && p.present
        && let Some((icon, word, color)) = hp_word(p.hp(), p.max_hp)
    {
        parts.push(part(
            format!("{icon} {word}"),
            theme::color(color),
            Act::None,
        ));
    }
    if !p.present {
        parts.push(part(
            format!("{} Absent", icons::ABSENT),
            c.muted,
            Act::None,
        ));
    }
    if p.present && p.initiative.is_none() {
        parts.push(Part {
            underline: true,
            ..part("No initiative".into(), c.accent, Act::Initiative)
        });
    }
    let conc = p.concentrates().then(|| {
        part(
            format!("{} Conc", icons::CONCENTRATING),
            c.participant.concentrating,
            Act::None,
        )
    });
    parts.extend(conc);
    for (shown, &at) in order.iter().take(conditions).enumerate() {
        let short = short.filter(|_| shown == 0);
        parts.extend(condition_parts(&p.conditions[at], at, short));
    }
    if order.len() > conditions {
        parts.push(part(
            crate::design::count(order.len() - conditions, "more", "more").replace(' ', "\u{a0}"),
            c.participant.condition,
            Act::More,
        ));
    }
    if !["party", "enemies"].contains(&p.side.as_str()) {
        parts.push(part(
            crate::design::reader::human_label(&p.side),
            c.side.other,
            Act::None,
        ));
    }
    if p.npc_identity() {
        parts.push(part(
            format!("as {}", p.definition.name),
            c.muted,
            Act::None,
        ));
    }
    let changes = p
        .changes
        .as_ref()
        .filter(|_| p.stat_changes())
        .map(|changes| changes.overrides.table_bonuses(&changes.base));
    if let Some(list) = changes {
        if bonuses == Bonuses::None && !list.is_empty() {
            parts.push(part(
                format!(
                    "{}\u{a0}{}",
                    icons::CHANGED,
                    crate::design::count(list.len(), "change", "changes")
                )
                .replace(' ', "\u{a0}"),
                c.participant.changed,
                Act::Changes,
            ));
        } else {
            parts.push(part(
                format!("{}\u{a0}Changed", icons::CHANGED),
                c.participant.changed,
                Act::None,
            ));
            let shown = match bonuses {
                Bonuses::All => list.len(),
                Bonuses::One => 1,
                Bonuses::None => 0,
            };
            for bonus in list.iter().take(shown) {
                parts.push(part(
                    bonus.replace(' ', "\u{a0}"),
                    c.participant.changed,
                    Act::None,
                ));
            }
            if bonuses == Bonuses::One && list.len() > 1 {
                parts.push(part(
                    crate::design::count(list.len() - 1, "more", "more").replace(' ', "\u{a0}"),
                    c.participant.changed,
                    Act::Changes,
                ));
            }
        }
    }
    if p.loot_ready() {
        parts.push(part(
            format!("{}\u{a0}Loot", icons::LOOT),
            c.accent,
            Act::None,
        ));
    }
    if inline && let Some(sync) = run.row_sync_word(index) {
        let status = sync_status(sync);
        let state = if sync == SyncState::Conflict {
            part(status.word.to_string(), status.color, Act::Conflict)
        } else {
            part(
                format!("{} {}", status.icon, status.word),
                status.color,
                Act::None,
            )
        };
        parts.push(Part {
            mark: true,
            ..state
        });
    }
    if let Some(dc) = run.conc_save_dc(index) {
        // R7: right after the row's own `Conc` mark the save says `save DC 10`.
        let beside = parts
            .last()
            .is_some_and(|last| last.color == c.participant.concentrating);
        parts.push(part(
            if beside {
                format!("save DC {dc}")
            } else {
                format!("Conc save DC {dc}")
            },
            c.participant.concentrating,
            Act::ConcSave(run.conc_save_bonus(index)),
        ));
    }
    parts
}

/// The order a row shows its conditions in: the effects first (on the turn's row, one due on
/// this turn leads), then the plain conditions (section 1.4). Each is its place in the row's
/// conditions.
fn condition_order(run: &Run, index: usize) -> Vec<usize> {
    let conditions = &run.state().participants[index].conditions;
    let turn = run.current() == Some(index);
    let mut effects: Vec<usize> = (0..conditions.len())
        .filter(|&at| conditions[at].is_effect())
        .filter(|&at| !matches!(&conditions[at],Condition::Effect(e) if run.state().phase==Phase::Running && e.from.is_some() && matches!(e.time,Time::Uses{left,uses} if left==uses)))
        .collect();
    // A due reminder leads. A count with a direct action takes priority over
    // plain words so folding a long effect cannot hide the only visible counter.
    effects.sort_by_key(|&at| {
        let condition = &conditions[at];
        (turn && !condition.due(), condition.count().is_none())
    });
    effects.extend((0..conditions.len()).filter(|&at| !conditions[at].is_effect()));
    effects
}

/// An official condition's name (`Poisoned`, `Exhaustion (2)`): it has a rule to open.
fn official(name: &str) -> bool {
    let base = name.split(" (").next().unwrap_or(name).trim();
    crate::encounter_run::effect::CONDITIONS
        .iter()
        .any(|(_, official)| official.eq_ignore_ascii_case(base))
}

/// FD8: words of more than four show their first four and `…`.
fn first_words(words: &str) -> String {
    if words.split_whitespace().count() > 4 {
        let first: Vec<&str> = words.split_whitespace().take(4).collect();
        format!("{}…", first.join(" "))
    } else {
        words.to_owned()
    }
}

/// One condition's parts: its name, then its count after a space (or ` · ` for the words of
/// a time), each its own target. An official condition's name opens its rule; other words
/// open Conditions. A count of uses spends one, a recharge marks it spent or rolls for it, and
/// `time is up` removes the effect. `short` stands for the name in a tight row.
fn condition_parts(condition: &Condition, at: usize, short: Option<&str>) -> Vec<Part> {
    let c = colors();
    let name = condition.name();
    let name_act = if official(name) {
        Act::Rule(name.to_owned())
    } else {
        Act::Conditions
    };
    let part = |words: String, color: Hsla, act: Act, joined: bool| Part {
        words,
        color,
        act,
        underline: false,
        mark: false,
        joined,
    };
    let Some(count) = condition.count() else {
        let words = short.map_or_else(|| first_words(&condition.words()), str::to_owned);
        return vec![part(words, c.participant.condition, name_act, false)];
    };
    let words = short.map_or_else(|| first_words(name), str::to_owned);
    let effect = |act| Act::Effect(act, at, name.to_owned());
    let (words_of_count, color, act) = match condition.time() {
        Some(Time::Rounds { left: 0, .. }) => (
            format!("{} {count}", icons::WARN),
            c.result.warning,
            effect(EffectAct::Remove),
        ),
        Some(Time::Uses { .. }) => (count, c.participant.condition, effect(EffectAct::Spend)),
        Some(Time::Recharge { spent: true, .. }) => (
            format!("{count} {}", icons::DICE),
            c.participant.condition,
            effect(EffectAct::Recharge),
        ),
        Some(Time::Recharge { .. }) => {
            (count, c.participant.condition, effect(EffectAct::Recharge))
        }
        _ => (count, c.participant.condition, Act::Conditions),
    };
    // `Bless 9`, but `Bless · last round`.
    let joined = words_of_count.starts_with(|c: char| c.is_ascii_digit())
        || !matches!(condition.time(), Some(Time::Rounds { .. }));
    vec![
        part(words, c.participant.condition, name_act, false),
        part(words_of_count.replace(' ', "\u{a0}"), color, act, joined),
    ]
}

/// The separator between two parts: ` · ` that keeps to its next word.
const DOT: &str = " ·\u{a0}";

/// The words of `parts` on one line, with their separators.
fn line_text(parts: &[Part]) -> String {
    let mut text = String::new();
    for (at, part) in parts.iter().enumerate() {
        if at > 0 {
            text.push_str(if part.joined { " " } else { DOT });
        }
        text.push_str(&part.words);
    }
    text
}

/// The width of `parts` on one line in `ty` at `size`.
fn line_width(window: &Window, parts: &[Part], ty: Type, size: Pixels) -> f32 {
    let width = measure::width_at(window, ty, Some(size), &line_text(parts));
    // Short counters and labels still need a full target.
    let extra = parts
        .iter()
        .filter(|part| part.act != Act::None)
        .map(|part| {
            let actual = measure::width_at(window, ty, Some(size), &part.words);
            let target = if part.act == Act::Conflict {
                conflict_status(&part.words).link_width(window)
            } else {
                theme::MIN_TARGET
            };
            f32::from(target - actual).max(0.0)
        })
        .sum::<f32>();
    f32::from(width) + extra
}

/// The decision and total appear while a save awaits its damage roll. The full
/// damage or defence result takes their place once it is known.
fn row_result(run: &Run, index: usize) -> Option<String> {
    if run.inline_initiative(index).is_some() && Run::invalid_total(&run.total_text(index)) {
        return Some("Enter a whole number.".into());
    }
    if run.row_chance(index).is_some() {
        return None;
    }
    run.row_badge(index).or_else(|| run.save_outcome(index))
}

/// Fit the state words into the same column on every row. A narrow window has
/// room under the name instead. A tall row can keep a result under the column.
fn fit_line(
    run: &Run,
    index: usize,
    scale: RunScale,
    columns: &RowColumns,
    window: &Window,
    two_lines: bool,
) -> Line {
    let p = &run.state().participants[index];
    let role = Type::Body;
    let size = px(scale.condition);
    let room = if columns.state_width > 1.0 {
        columns.state_width
    } else {
        columns.temp_right + columns.bar_inset - columns.name_left
    } - 6.0;
    let badge = row_result(run, index);
    let badge_width = badge.as_ref().map_or(0.0, |badge| {
        f32::from(theme::S + measure::width_at(window, Type::Small, None, badge))
    });
    let stacked = two_lines && badge.is_some();
    let room = if stacked || !p.present {
        room
    } else {
        (room - badge_width).max(48.0)
    };
    let more = |n| Part {
        words: format!("+{n}"),
        act: Act::More,
        color: colors().participant.condition,
        mark: false,
        joined: true,
        underline: false,
    };
    let fits = |parts: &[Part], ty: Type, size: Pixels| line_width(window, parts, ty, size) <= room;
    let mut bonuses = Bonuses::All;
    let order = condition_order(run, index);
    let mut shown = order.len();
    let mut short: Option<String> = None;
    let build = |shown, bonuses, short: Option<&str>| {
        parts(
            run,
            index,
            columns.inline_state,
            &order,
            shown,
            bonuses,
            short,
        )
    };
    let mut parts = build(shown, bonuses, None);
    let first_effect = order
        .first()
        .map(|&at| &p.conditions[at])
        .filter(|condition| condition.count().is_some())
        .map(|condition| condition.name().to_owned());
    loop {
        if fits(&parts, role, size) {
            break;
        }
        if two_lines && !stacked {
            for (ty, at) in [(role, size), (Type::Small, px(scale.mark))] {
                let end = (1..parts.len())
                    .rev()
                    .find(|&i| !parts[i].joined && fits(&parts[..i], ty, at));
                if let Some(wrap) = end.filter(|&i| fits(&parts[i..], ty, at)) {
                    return Line {
                        parts,
                        small: ty == Type::Small,
                        wrap: Some(wrap),
                        ..Line::default()
                    };
                }
            }
        }
        if shown > 0
            && matches!(
                run.row_sync_word(index),
                Some(SyncState::Matching | SyncState::FirstRead | SyncState::Off)
            )
        {
            parts.retain(|part| !part.mark);
            if fits(&parts, role, size) {
                break;
            }
        }
        if bonuses != Bonuses::None && p.changes.is_some() && p.stat_changes() {
            bonuses = if bonuses == Bonuses::All {
                Bonuses::One
            } else {
                Bonuses::None
            };
        } else if shown == 2
            && short.is_none()
            && let Some(name) = &first_effect
        {
            // Before the first effect is alone with `N more`, its name gives up words so the
            // next condition keeps its place: `Legendary… 2 of 3 · Prone · 1 more`.
            let whole = line_width(window, &parts, role, size);
            let name_width = f32::from(measure::width_at(window, role, Some(size), name));
            let room_for_name = room - (whole - name_width);
            let cut = crate::design::words_that_fit_by(name, room_for_name, |words| {
                f32::from(measure::width_at(window, role, Some(size), words))
            });
            if cut == *name || cut == "…" {
                shown -= 1;
            } else {
                short = Some(cut);
                let trial = build(shown, bonuses, short.as_deref());
                if !fits(&trial, role, size) {
                    short = None;
                    shown -= 1;
                }
            }
        } else if shown > 1 {
            short = None;
            shown -= 1;
        } else {
            break;
        }
        parts = build(shown, bonuses, short.as_deref());
    }
    let small = !fits(&parts, role, size);
    let (ty, at) = if small {
        (Type::Small, px(scale.mark))
    } else {
        (role, size)
    };
    if p.present
        && !fits(&parts, ty, at)
        && let Some((icon, _, _)) = hp_word(p.hp(), p.max_hp)
        && let Some(health) = parts.first_mut()
        && health.words.starts_with(icon)
    {
        health.words = icon.to_owned();
        health.mark = true;
    }
    if !p.present && !fits(&parts, ty, at) {
        // Keep Absent first and offer all effects through their count.
        let folded = build(0, Bonuses::None, None);
        parts = folded
            .into_iter()
            .enumerate()
            .filter_map(|(pos, part)| {
                (pos == 0 || matches!(part.act, Act::More | Act::Conflict)).then_some(part)
            })
            .collect();
        if !fits(&parts, ty, at)
            && let Some(count) = parts.iter_mut().find(|part| part.act == Act::More)
        {
            *count = more(order.len());
        }
        if !fits(&parts, ty, at) {
            parts.truncate(1);
        }
    }
    if !fits(&parts, ty, at) {
        // The HP fraction, portrait and card already give the secondary facts.
        // Keep a pending choice and the first active condition ahead of those facts.
        if parts.iter().any(|part| part.mark || part.act != Act::None) {
            parts.retain(|part| part.mark || part.act != Act::None);
        } else {
            parts.truncate(1);
            if let Some(part) = parts.first_mut() {
                part.words = crate::design::words_that_fit_by(&part.words, room, |words| {
                    f32::from(measure::width_at(window, ty, Some(at), words))
                });
            }
        }
        if !fits(&parts, ty, at) {
            if let Some(pos) = parts
                .iter()
                .position(|part| matches!(part.act, Act::Conditions | Act::Rule(_)))
            {
                let available = room - line_width(window, &parts, ty, at)
                    + f32::from(measure::width_at(window, ty, Some(at), &parts[pos].words));
                parts[pos].words = crate::design::words_that_fit_by(
                    &parts[pos].words,
                    available.max(0.0),
                    |words| f32::from(measure::width_at(window, ty, Some(at), words)),
                );
            }
            if !fits(&parts, ty, at) {
                if let Some(choice) = parts
                    .iter()
                    .find(|part| {
                        matches!(part.act, Act::Conflict | Act::ConcSave(_) | Act::Initiative)
                    })
                    .or_else(|| {
                        parts
                            .iter()
                            .find(|part| part.mark && part.words.contains(' '))
                    })
                {
                    parts = vec![choice.clone()];
                    if !order.is_empty() {
                        parts.push(more(order.len()));
                        if !fits(&parts, ty, at) {
                            parts[0].words = match parts[0].act {
                                Act::Conflict => "Fix".to_owned(),
                                Act::Initiative => "Init?".to_owned(),
                                Act::ConcSave(_) => {
                                    format!("DC {}", run.conc_save_dc(index).unwrap_or_default())
                                }
                                _ => parts[0]
                                    .words
                                    .split_whitespace()
                                    .next()
                                    .unwrap_or_default()
                                    .to_owned(),
                            };
                        }
                    }
                } else if let Some(counter) = parts
                    .iter()
                    .position(|part| matches!(part.act, Act::Effect(..)))
                {
                    // A short count of hidden conditions leaves the first effect actionable.
                    let hidden = order.len().saturating_sub(1);
                    parts.truncate(counter + 1);
                    if hidden > 0 {
                        parts.push(more(hidden));
                    }
                    if !fits(&parts, ty, at) {
                        parts.drain(..counter);
                    }
                } else {
                    parts.retain(|part| part.mark);
                    if !order.is_empty() {
                        parts.push(more(order.len()));
                    }
                }
            }
        }
    }
    Line {
        used: line_width(window, &parts, ty, at),
        parts,
        small,
        badge_below: stacked,
        wrap: None,
    }
}

/// The row's second line, drawn: each part in its colour, a press where it has one.
fn second_line(
    p: &Participant,
    shown: ShownRow,
    line: &Line,
    scale: RunScale,
    live: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (ty, size) = if line.small {
        (Type::Small, px(scale.mark))
    } else {
        (Type::Body, px(scale.condition))
    };
    let row = || {
        kit::flex_row()
            .items_center()
            .h(theme::MIN_TARGET)
            .whitespace_nowrap()
            .min_w_0()
    };
    let mut words = row();
    let mut lines = kit::v_flex();
    for (at, part) in line.parts.iter().enumerate() {
        if line.wrap == Some(at) {
            lines = lines.child(words);
            words = row();
        } else if at > 0 {
            words = words.child(
                div()
                    .ty(ty)
                    .text_size(size)
                    .text_color(c.muted)
                    .whitespace_nowrap()
                    .child(if part.joined { "\u{a0}" } else { DOT }),
            );
        }
        if part.act == Act::Conflict {
            let status = conflict_status(&part.words);
            words = if live {
                words.child(conflict_link(p, status, cx))
            } else {
                words.child(kit::status(&status))
            };
            continue;
        }
        let id = ElementId::Name(format!("run-row-{}-part-{at}", p.key).into());
        let mut element = div()
            .id(id)
            .ty(if part.mark { Type::Heading } else { ty })
            .text_size(if part.mark { px(scale.mark) } else { size })
            .text_color(part.color)
            .whitespace_nowrap()
            .when(part.underline || (live && part.act != Act::None), |words| {
                words.underline()
            })
            .map(|el| {
                if part.mark
                    && let Some((icon, word)) = part.words.split_once(' ')
                {
                    el.flex().gap(theme::XS).child(icon.to_owned()).child(
                        kit::text(Type::Small, part.color, word.to_owned())
                            .text_size(px(scale.mark)),
                    )
                } else {
                    el.child(part.words.clone())
                }
            });
        if live && part.act != Act::None {
            let (act, key) = (part.act.clone(), p.key.clone());
            element = element
                .map(kit::row_control)
                .min_h(theme::MIN_TARGET)
                .min_w(theme::MIN_TARGET)
                .flex()
                .items_center()
                .cursor_pointer()
                .on_click(
                    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        cx.notify();
                        let Some(run) = root.app.encounters.run_mut() else {
                            return;
                        };
                        let Some(index) = shown.resolve(run) else {
                            return;
                        };
                        match act.clone() {
                            Act::Conditions | Act::More => run.conditions_for(index),
                            Act::Changes => run.inspect_record(index, RowFocus::Changes),
                            Act::Initiative => {
                                run.open_initiative(index);
                            }
                            Act::Rule(name) => read_rule(root, index, &name, window, cx),
                            // A press on a counter or a concentration mark acts on its own row
                            // and keeps the selection, its targets and the rolled damage.
                            Act::Effect(act, at, name) => {
                                let condition = run.state().participants[index]
                                    .conditions
                                    .get(at)
                                    .filter(|condition| condition.name() == name);
                                let empty = matches!(
                                    condition.and_then(Condition::time),
                                    Some(Time::Uses { left: 0, .. })
                                );
                                if empty {
                                    // None left: the row menu has Refill; a press gives none back.
                                    kit::menu::open_popup(row_menu_id(&key), window, cx);
                                } else if condition.is_some() {
                                    run.run_command(match act {
                                        EffectAct::Spend => Command::Spend(index, at),
                                        EffectAct::Recharge => Command::Recharge(index, at),
                                        EffectAct::Remove => Command::RemoveCondition(index, at),
                                    });
                                }
                            }
                            Act::ConcSave(bonus) => {
                                if bonus.is_some() {
                                    run.roll_conc_save(index);
                                } else {
                                    kit::menu::open_popup(row_menu_id(&key), window, cx);
                                }
                            }
                            Act::None | Act::Conflict => {}
                        }
                    }),
                );
            let name = act_name(p, &part.act, &part.words);
            let element = if matches!(part.act, Act::Rule(_) | Act::Effect(..) | Act::ConcSave(_)) {
                element.with_tooltip(name.clone())
            } else {
                element
            };
            words = words.child(kit::named_target(element, gpui::Role::Button, name));
        } else {
            words = words.child(kit::target(element, part.words.clone()));
        }
    }
    lines.child(words).into_any_element()
}

/// A rule is reading, not a change of target. Give Lookup the keyboard so
/// Escape closes the rule before it can clear the pending amount.
fn read_rule(
    root: &mut SplatRoot,
    index: usize,
    name: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(run) = root.app.encounters.run_mut() {
        if let Some(rule) = condition_rule(run, name) {
            run.page.request_lookup(rule);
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

/// The name of a part's press, as its hover and the accessibility tree give it.
fn act_name(p: &Participant, act: &Act, words: &str) -> String {
    let condition = |at: usize| p.conditions.get(at);
    let who = p.shown_name();
    match act {
        Act::ConcSave(bonus) => match bonus {
            Some(bonus) => format!(
                "Roll the concentration save of {} ({})",
                who,
                crate::design::signed(*bonus)
            ),
            None => format!("Record the concentration save of {who}"),
        },
        Act::Initiative => format!("No initiative for {who}"),
        Act::Rule(name) => format!("Rule: {name}"),
        Act::Effect(EffectAct::Remove, _, name) => format!("Remove {name}"),
        Act::Effect(EffectAct::Spend, at, name) => match condition(*at).and_then(Condition::time) {
            Some(Time::Uses { left: 0, .. }) => {
                format!("No use of {name} of {who} is left: open its menu")
            }
            _ => format!("Spend one use of {name} of {who}"),
        },
        Act::Effect(EffectAct::Recharge, at, name) => {
            match condition(*at).and_then(Condition::time) {
                Some(Time::Recharge {
                    spent: true,
                    recharge,
                }) => {
                    let range = if recharge[0] == recharge[1] {
                        recharge[0].to_string()
                    } else {
                        format!("{}–{}", recharge[0], recharge[1])
                    };
                    format!("Roll 1d6. {range} makes it ready")
                }
                _ => format!("Mark {name} spent"),
            }
        }
        Act::More => format!("Read all conditions for {who}"),
        Act::Conditions | Act::Changes | Act::None | Act::Conflict => words.to_owned(),
    }
}

/// The accessible name of a row: every fact it shows, as `row_name` gives it.
fn row_name(
    p: &Participant,
    turn: TurnMark,
    sync: Option<SyncState>,
    chance: Option<String>,
) -> String {
    let display = |value: Option<i64>| value.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let mut parts = vec![
        p.shown_name(),
        p.side.clone(),
        format!(
            "HP {}",
            crate::design::fraction(display(p.hp()), display(p.max_hp))
        ),
        format!("Temp {}", p.temporary_hp),
        format!("AC {}", display(p.armor_class)),
        format!("Initiative {}", display(p.initiative)),
    ];
    if let Some(value) = perception(p) {
        parts.push(format!("Passive Perception {value}"));
    }
    if let Some(chance) = chance {
        parts.push(format!("{chance} to hit"));
    }
    match turn {
        TurnMark::Current => parts.push("Current turn".into()),
        TurnMark::Next => parts.push("Next up".into()),
        TurnMark::None => {}
    }
    if !p.present {
        parts.push("Absent".into());
    }
    if let Some((_, word, _)) = hp_word(p.hp(), p.max_hp) {
        parts.push(word.into());
    }
    if p.concentrates() {
        parts.push("Concentrating".into());
    }
    parts.extend(
        p.conditions
            .iter()
            .map(crate::encounter_run::Condition::words),
    );
    if p.loot_ready() {
        parts.push("Loot".into());
    }
    if let Some(sync) = sync {
        parts.push(sync_status(sync).word.to_string());
    }
    parts.join(", ")
}

/// One roster row, laid out by the list's `plan` (`at` is its place in the order): the turn
/// bar, the initiative and the turn mark, the side's mark, the picture, the name, AC (or the
/// save owed), temporary HP, HP and its bar, and the state words in their column, on the name
/// line; the second line under the name, reaching under AC and temporary HP.
#[allow(clippy::too_many_arguments)]
pub(super) fn row(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    turn: TurnMark,
    plan: &Plan,
    (at, use_): (usize, Use),
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.state().participants[index];
    let layout = &plan.rows[at];
    let columns = &plan.columns;
    let scale = plan.scale;
    let live = use_ == Use::Live;
    let current = turn == TurnMark::Current;
    let selected = live && run.is_target(index);
    let sync = run.row_sync_word(index);
    let chance = run.row_chance(index);
    let text = if p.present {
        c.text
    } else {
        c.participant.absent
    };
    let height = px(plan.height);
    let name_line = px(26.0);
    let line_top = px(plan.line_y) - name_line / 2.0;
    let initiative_words = p
        .initiative
        .map_or_else(|| "—".to_owned(), |n| n.to_string());
    let mark = match turn {
        TurnMark::Current => Some(("TURN", c.turn.current)),
        TurnMark::Next => Some(("NEXT", c.turn.next)),
        TurnMark::None => None,
    };
    let initiative_width = px(columns.initiative_right - 6.0) - theme::XS;
    let editor = run.inline_initiative(index).filter(|_| live);
    let editing = editor.is_some();
    // The initiative, with the turn mark under it (beside it in narrow columns), or a field
    // while the DM changes it.
    let initiative: AnyElement = if let Some(editor) = editor {
        use view::InitiativeEvent;

        let text = run.total_text(index);
        let name = format!("Initiative for {}", p.name);
        let focus = run.page.wants_row(&p.key, RowFocus::InlineTotal);
        // The field keeps the column's place, so the name after it does not move; it stays
        // inside the column, clear of the side's mark, and is tight, so a whole total shows.
        div()
            .relative()
            .w(initiative_width)
            .h(name_line)
            .flex_none()
            .child(
                div()
                    .key_context("RunField")
                    .absolute()
                    .left_0()
                    .top((name_line - Density::Read.control()) / 2.0)
                    .w(initiative_width)
                    .child(
                        kit::TextField::new(
                            ElementId::Name(format!("run-live-initiative-{}", p.key).into()),
                            text,
                        )
                        .name(name)
                        .tight()
                        .focus_selected(focus)
                        .on_change(kit::on_edit(cx, move |root, words: &str| {
                            if let Some(run) = root.app.encounters.run_mut() {
                                editor.handle(run, InitiativeEvent::Edit(words));
                            }
                        }))
                        .on_enter(super::on_run_plain(cx, move |run| {
                            editor.handle(run, InitiativeEvent::Submit)
                        }))
                        .on_escape(super::on_run_plain(cx, move |run| {
                            editor.handle(run, InitiativeEvent::Cancel)
                        }))
                        .on_blur(super::on_run_plain(cx, move |run| {
                            editor.handle(run, InitiativeEvent::Blur)
                        })),
                    ),
            )
            .into_any_element()
    } else {
        let number = div()
            .ty(Type::Numeral)
            .text_size(px(scale.stat))
            .text_color(if current { c.turn.current } else { c.muted })
            .child(initiative_words);
        let word = mark.map(|(word, color)| {
            if live {
                return kit::icon(
                    if current {
                        icons::MAJOR_EVENT
                    } else {
                        icons::NEXT
                    },
                    Type::Strong,
                    color,
                )
                .into_any_element();
            }
            div()
                .ty(Type::Label)
                .text_size(px(scale.mark))
                .text_color(color)
                .child(word)
                .into_any_element()
        });
        let column = div()
            .id(ElementId::Name(
                format!("run-row-{}-initiative", p.key).into(),
            ))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(theme::XS)
            .w(initiative_width)
            .h(name_line)
            .flex_none();
        let column = column.children(word).child(number);
        // The whole column, number and turn word, is the initiative's place in the row.
        let column = kit::target(column, format!("Initiative of {}", p.name));
        if live && run.state().phase == Phase::Running && (!selected || run.page.also().is_empty())
        {
            let key = p.key.clone();
            // The number's own press: the row under it does not also select, so the keyboard goes to the field, not to Amount.
            let column = kit::row_control(column)
                .cursor_pointer()
                .on_click(
                    cx.listener(move |root: &mut SplatRoot, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        let Some(run) = root.app.encounters.run_mut() else {
                            return;
                        };
                        let Some(index) =
                            run.state().participants.iter().position(|p| p.key == key)
                        else {
                            return;
                        };
                        run.open_initiative(index);
                        cx.notify();
                    }),
                );
            kit::named_target(
                kit::WithTooltip::with_tooltip(column, "Change initiative"),
                gpui::Role::Button,
                format!("Change initiative for {}", p.name),
            )
            .into_any_element()
        } else {
            column.into_any_element()
        }
    };
    let picture = px(columns.picture.min(plan.height - 4.0).max(16.0));
    let art = run.row_art(&root.ctx, p);
    // The column reserves the turn face, but fit each name and tag in the face it uses.
    let shown = p.shown_name();
    let name_type = if current { Type::Name } else { Type::Body };
    let visible = measure::fit_name_at(
        window,
        name_type,
        px(scale.name),
        &shown,
        px(columns.name_width) - theme::S,
    );
    let name_color = if live && current {
        c.turn.current
    } else if selected {
        c.accent
    } else {
        text
    };
    let name = div()
        .w(px(columns.name_width))
        .flex_none()
        .min_h(name_line)
        .flex()
        .items_center()
        .child(kit::target(
            kit::text::one_line(name_type, name_color, visible)
                .w_full()
                .text_size(px(scale.name))
                .line_height(px(scale.name * 1.25)),
            format!("Name of {shown}"),
        ));
    let display = |value: Option<i64>| value.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let cell = |width, words: String| {
        kit::h_flex()
            .flex_none()
            .w(px(width))
            .h(name_line)
            .child(kit::text(Type::Numeral, c.muted, words))
    };
    // The slot between the initiative and the name: the side's mark and the picture, or, while
    // this row is one of several targets, its ½ mark in their place, so the mark never covers
    // the initiative or the name at any width (`half_mark`).
    let acting = run.armed().filter(|armed| live && armed.actor == index);
    let identity = match (half_mark(run, index, selected, cx), acting) {
        (Some(mark), _) => div()
            .w(px(scale.name * 0.7 + columns.picture))
            .h(name_line)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(mark)
            .into_any_element(),
        (None, actor) if live && (actor.is_some() || selected) && !editing => {
            let opener = row_menu_id(&p.key);
            let id = ElementId::Name(format!("run-row-more-{}", p.key).into());
            let button = if let Some(actor) = actor {
                let label = format!(
                    "Acting: {shown} · {}",
                    crate::rolls::link_label(&actor.link)
                );
                let icon = if run.save_caster().is_some() {
                    icons::SPELL
                } else {
                    icons::ATTACK
                };
                kit::IconButton::new(id, icon, label.clone())
                    .row_menu(&opener, window, cx)
                    .hint(if run.key_row() == index {
                        format!("{label}. More actions (Shift+F10)")
                    } else {
                        format!("{label}. More actions")
                    })
            } else {
                kit::IconButton::more(id, &shown).row_menu(&opener, window, cx)
            };
            kit::h_flex()
                .map(kit::row_control)
                .w(px(scale.name * 0.7 + columns.picture))
                .h(name_line)
                .flex_none()
                .justify_center()
                .child(button.on_click(move |_, window, cx| {
                    kit::menu::open_popup(opener.clone(), window, cx);
                    cx.stop_propagation();
                }))
                .into_any_element()
        }
        (None, _) => kit::flex_row()
            .flex_none()
            .child(kit::target(
                div()
                    .w(px(scale.name * 0.7))
                    .h(name_line)
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(side_mark(&p.side, scale.name * 0.55)),
                format!("Side mark of {}", p.name),
            ))
            .child(
                div()
                    .w(px(columns.picture))
                    .h(name_line)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(super::portrait(
                        art,
                        &p.name,
                        picture.min(px(columns.picture)),
                        !p.present,
                    )),
            )
            .into_any_element(),
    };
    let first = kit::flex_row()
        .absolute()
        .left_0()
        .top(line_top)
        .w_full()
        .items_start()
        .child(div().w(px(6.0) + theme::XS).flex_none())
        .child(initiative)
        .child(div().w(px(columns.gap)).flex_none())
        .child(identity)
        .child(div().w(px(view::PICTURE_GAP)).flex_none())
        .child(name)
        .child(cell(columns.ac_width, display(p.armor_class)))
        .when(columns.temp_width > 0., |row| {
            row.child(if plan.aiming {
                let words = chance.clone().unwrap_or_else(|| "—".to_owned());
                kit::h_flex()
                    .flex_none()
                    .w(px(columns.temp_width))
                    .h(name_line)
                    .child(kit::target(
                        kit::text(Type::Small, c.accent, words.clone()),
                        format!("{shown} · {words} to hit"),
                    ))
            } else {
                cell(columns.temp_width, display(perception(p)))
            })
        })
        .child(
            kit::h_flex()
                .h(name_line)
                .w(px(columns.hp_width))
                .flex_none()
                .child(life(p, scale, current)),
        );
    let condition_line = px(24.0);
    let second_room = px(columns.temp_right + columns.bar_inset - columns.name_left);
    let second_top = line_top + name_line;
    let state_top = if !plan.beside {
        second_top
    } else if layout.badge_below || layout.wrap.is_some() {
        line_top - px(12.0)
    } else {
        line_top
    };
    let has_line = !layout.parts.is_empty();
    let second = has_line.then(|| {
        div()
            .absolute()
            .left(px(if plan.beside {
                columns.hp_right
            } else {
                columns.name_left
            }))
            .top(state_top)
            .w(if plan.beside {
                px(columns.state_width)
            } else {
                second_room
            })
            .child(second_line(
                p,
                run.shown_row(index),
                layout,
                scale,
                live,
                cx,
            ))
    });
    // A result shares the column or line under the name. Keep its full words on hover.
    let detail = run
        .row_badge_detail(index)
        .filter(|_| !editing || !Run::invalid_total(&run.total_text(index)));
    let badge = row_result(run, index).map(|badge| {
        let stack = layout.badge_below && has_line;
        let after = if stack || !has_line {
            px(0.)
        } else {
            px(layout.used) + theme::S
        };
        let start = if plan.beside {
            px(columns.hp_right)
        } else {
            px(columns.name_left)
        };
        let room = (if plan.beside {
            px(columns.state_width)
        } else {
            second_room
        }) - after
            - theme::XS;
        let result = format!("{shown} · {badge}");
        let fits = |text: &str| measure::width_at(window, Type::Small, None, text) <= room;
        let display = if fits(&badge) {
            badge.clone()
        } else {
            let short = badge.replace(" damage (half)", " ½").replace(" damage", "");
            let short = short.replace("if it hits, ", "if hit ");
            if fits(&short) {
                short
            } else {
                // Keep the applied or conditional amount ahead of extra defence details.
                let damage = badge.split(" · ").find(|part| {
                    part.contains(" damage") && part.contains(|c: char| c.is_ascii_digit())
                });
                damage.map_or(short, |part| {
                    part.replace(" damage (half)", " ½")
                        .replace("if it hits, ", "if hit ")
                        .replace(" damage", "")
                })
            }
        };
        let words = div()
            .ty(Type::Small)
            .text_color(c.accent)
            .max_w(room.max(px(0.0)))
            .truncate()
            .child(display);
        // A rolled attack's dice and run change: on hover, and as the words' name.
        let words = match detail.clone() {
            Some(detail) => kit::target(
                div().child(kit::WithTooltip::with_tooltip(
                    words
                        .id(ElementId::Name(format!("run-row-roll-{}", p.key).into()))
                        .role(gpui::Role::Label)
                        .aria_label(detail.clone()),
                    format!("{badge}\n{detail}"),
                )),
                detail,
            )
            .into_any_element(),
            None => kit::named_target(
                words
                    .id(ElementId::Name(format!("run-row-roll-{}", p.key).into()))
                    .with_tooltip(badge),
                gpui::Role::Label,
                result,
            )
            .into_any_element(),
        };
        div()
            .absolute()
            .top(if stack {
                state_top + condition_line
            } else if plan.beside {
                line_top
            } else {
                second_top
            })
            .left(start + after)
            .h(condition_line)
            .flex()
            .items_center()
            .child(words)
    });
    let row = div()
        .id(ElementId::Name(format!("run-row-{}", p.key).into()))
        .relative()
        .w_full()
        .h(height)
        .flex_none()
        .when(selected && !current, kit::selected_look)
        .when(current, |row| {
            row.bg(c.current_row).when(!live, |row| {
                row.border(theme::FOCUS_WIDTH)
                    .border_color(c.turn.current)
                    .rounded(px(2.0))
            })
        })
        .when(live && !selected && !current, |row| {
            row.hover(|s| s.bg(c.hover))
        })
        .child(
            // The current turn's bar at the left edge.
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(TURN_BAR)
                .h_full()
                .when(current, |bar| bar.bg(c.turn.current)),
        )
        // A selected turn row keeps its turn look, with the selection's mark beside the bar.
        .when(selected && current, |row| {
            row.child(kit::selected_mark().left(TURN_BAR + theme::XS / 2.0))
        })
        .child(first)
        .children(second)
        .children(badge)
        // The keyboard's row, when Ctrl+Up or Ctrl+Down moved it off the selected row: the
        // focus ring inside the row's edge, with no fill and no bar, so it reads apart from the
        // turn (fill, bar and border) and from the targets (fill).
        .when(run.keyboard_mark() == Some(index), |row| {
            row.child(kit::target(
                div()
                    .absolute()
                    .inset(theme::XS / 2.0)
                    .border(theme::FOCUS_WIDTH)
                    .border_color(c.focus)
                    .rounded(theme::RADIUS_CONTROL),
                format!("Keyboard on {}", p.name),
            ))
        });
    // A name cut short is whole in hover; the effects' whole words and the save's DC too.
    let effects: Vec<String> = p
        .conditions
        .iter()
        .map(crate::encounter_run::Condition::words)
        .chain(
            run.conc_save_dc(index)
                .map(|dc| format!("Conc save DC {dc}")),
        )
        .collect();
    let side = if effects.is_empty() {
        p.side.clone()
    } else {
        format!("{}\n{}", p.side, effects.join(" · "))
    };
    let row = if live {
        row.with_tooltip(format!("{}\n{side}\n{}", shown, run.row_click_words(index)))
    } else {
        row.with_tooltip(format!("{shown}\n{side}"))
    };
    let row = kit::named_target(row, gpui::Role::Group, row_name(p, turn, sync, chance));
    if live {
        let key = p.key.clone();
        let row = row.cursor_pointer().on_click(cx.listener(
            move |root: &mut SplatRoot, event: &ClickEvent, _, cx| {
                let Some(run) = root.app.encounters.run_mut() else {
                    return;
                };
                let Some(index) = run.state().participants.iter().position(|p| p.key == key) else {
                    return;
                };
                let modifiers = event.modifiers();
                run.row_click(
                    index,
                    if modifiers.secondary(cx) {
                        view::RowClick::Ctrl
                    } else if modifiers.shift {
                        view::RowClick::Shift
                    } else {
                        view::RowClick::Plain
                    },
                );
                if run.page.panel() == crate::encounter_run::Panel::Conditions {
                    run.page.focus = Some(FocusTarget::Roster);
                }
                cx.notify();
            },
        ));
        let menu_id = row_menu_id(&p.key);
        let opener = menu_id.clone();
        let row = row.on_mouse_down(MouseButton::Right, move |_, window, cx| {
            kit::menu::open_popup(opener.clone(), window, cx);
        });
        let menu = row_menu(&menu_id, run, index, window, cx);
        let row = kit::target(row.aria_selected(selected), p.name.clone());
        return kit::v_flex()
            .w_full()
            .flex_none()
            .relative()
            .child(kit::layer::body_height_start(theme::M))
            .child(row)
            .children(menu)
            .child(kit::layer::room_end())
            .into_any_element();
    }
    row.into_any_element()
}

fn conflict_status(words: &str) -> kit::Status {
    let mut status = sync_status(SyncState::Conflict);
    status.word = words.to_owned().into();
    status
}

/// Select this specific conflict without also targeting the row underneath.
fn conflict_link(
    p: &Participant,
    status: kit::Status,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let key = p.key.clone();
    let name = format!("Review conflict for {}", p.shown_name());
    let id = ElementId::Name(format!("run-conflict-{key}").into());
    let link = kit::status_link(id, status)
        .hint(name.clone())
        .on_click(cx.listener(move |root, _: &ClickEvent, _, cx| {
            cx.stop_propagation();
            super::review_conflict(root, Some(&key));
            cx.notify();
        }));
    kit::target(
        kit::row_control(div())
            .flex_none()
            .whitespace_nowrap()
            .child(link),
        name,
    )
}

/// The row's menu: the armed action's rolls against it, a reroll with inspiration, or the
/// question that waits on it (`row_menu`). Open from a right-click, or by itself while it asks.
/// The id of a row's menu, by the participant's key: the right-click, Shift+F10 and a question
/// all open this one.
pub(super) fn row_menu_id(key: &str) -> ElementId {
    ElementId::Name(format!("run-row-menu-{key}").into())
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
    let shown = run.shown_row(index);
    let key = p.key.as_str();
    let name = p.shown_name();
    // Each choice is known by the row's key and its words; the kit closes the menu as it acts.
    let choice = |at: String,
                  heading: &str,
                  words: String,
                  choice: RowAction,
                  cx: &mut Context<SplatRoot>| {
        let spoken = choice.spoken(&name, heading, &words);
        let act = on_run(cx, move |run| choice.press(run));
        let item = kit::MenuItem::keyed(at, words);
        let item = if let Some(name) = spoken {
            item.accessible_name(name)
        } else {
            item
        };
        item.on_click(move |event, window, cx| act(event, window, cx))
    };
    let mut menu =
        kit::LayerMenu::new(id.clone()).height_limit(window.viewport_size().height * 0.75);
    match run.row_menu(index) {
        RowMenu::Question(question, choices) => {
            menu = menu.top(
                div()
                    .px(theme::S)
                    .py(theme::XS)
                    .max_w(px(320.0))
                    .child(kit::body_text(question)),
            );
            for (words, action) in choices {
                menu = menu.item(choice(format!("{key}:{words}"), "", words, action, cx));
            }
        }
        RowMenu::Sections(sections) => {
            // The counter heading already names the participant.
            let conditions = kit::MenuItem::new("Conditions");
            let conditions = match sections.last().and_then(|(_, items)| items.first()) {
                Some((_, action)) if action.is_counter() => conditions.rule_before(),
                _ => conditions.heading_before(name.clone()),
            };
            for (heading, items) in sections {
                for (at, (words, row_choice)) in items.into_iter().enumerate() {
                    let item = choice(
                        format!("{key}:{heading}:{at}:{words}"),
                        &heading,
                        words,
                        row_choice,
                        cx,
                    );
                    menu = menu.item(if at == 0 {
                        item.heading_before(heading.clone())
                    } else {
                        item
                    });
                }
            }
            let (presence, hint) = view::presence_action(p.present);
            let present = p.present;
            let concentrating = p.concentrates();
            let inspect = |field, cx: &mut Context<SplatRoot>| {
                on_run(cx, move |run| {
                    if let Some(index) = shown.resolve(run) {
                        run.inspect_record(index, field);
                    }
                })
            };
            menu = menu
                .item(conditions.key("C").on_click(on_run(cx, move |run| {
                    if let Some(index) = shown.resolve(run) {
                        run.conditions_for(index);
                    }
                })))
                .item(kit::MenuItem::new("Correct").on_click(inspect(RowFocus::CorrectTotal, cx)))
                .item(kit::MenuItem::new("Tag").on_click(inspect(RowFocus::Tag, cx)))
                .item(
                    kit::MenuItem::new(if concentrating {
                        "Clear concentration"
                    } else {
                        "Mark concentration"
                    })
                    .key("Shift+C")
                    .on_click(on_run(cx, move |run| {
                        if let Some(index) = shown.resolve(run) {
                            run.run_command(Command::Concentration(index, !concentrating));
                        }
                    })),
                )
                .item(
                    kit::MenuItem::new(presence)
                        .key("Shift+A")
                        .detail(hint)
                        .on_click(on_run(cx, move |run| {
                            if let Some(index) = shown.resolve(run) {
                                run.run_command(Command::Presence(index, !present));
                            }
                        })),
                );
            for condition in &p.conditions {
                let name = condition.name().to_owned();
                if condition_rule(run, &name).is_some() {
                    menu = menu.item(kit::MenuItem::new(format!("Read {name}")).on_click(
                        cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                            if let Some(index) =
                                root.app.encounters.run().and_then(|run| shown.resolve(run))
                            {
                                read_rule(root, index, &name, window, cx);
                            }
                        }),
                    ));
                }
            }
        }
    }
    Some(menu.on_row().into_any_element())
}
