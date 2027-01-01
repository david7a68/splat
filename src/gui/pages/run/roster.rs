//! The roster's rows and their menus. A live row selects on click and adds a target on Ctrl+click.
use super::keys::RunKey;
use super::{in_row, in_run, measure, named, on_row, on_run_plain, on_value};
use crate::content::dice_text::RollLink;
use crate::design::{HpState, hp_state, hp_word};
use crate::encounter_run::effect::{self, Move, Time};
use crate::encounter_run::rolling::{RowChoice, SAVES, Share};
use crate::encounter_run::view;
use crate::encounter_run::{
    Command, Condition, FocusTarget, Panel, Participant, Phase, RowFocus, Run,
};
use crate::gui::kit::{WithTooltip, motion};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Styled, Window, div, prelude::*, px,
};
use splat_party::combat_sync::SyncState;
use splat_party::party_bar::known as number;
use theme::{Density, RunScale, Type, colors};

const TURN_BAR: Pixels = px(6.0);
pub(super) const INITIATIVE_FIELD: Pixels = px(48.0);
pub(super) const NAME_LIMIT: Pixels = px(theme::RUN_REGULAR.name * 24.0);
const NAME_LEFT: f32 = 58.0 + 12.0;
const LINE: Pixels = px(26.0);
/// A roster this wide has large type and its states in a column.
pub(super) const WIDE: f32 = 760.0;
/// The line of the states under a name. A link there is higher than its words, at the lower side.
const UNDER: Pixels = px(18.0);
/// The end of a row, for its menu button or its half mark.
const TOOLS: f32 = 28.0;
/// What a narrow roster keeps for the word STATES when no row has a state.
const STATES: f32 = 52.0;
/// The longest name that a narrow roster shows whole before the states get more.
const NARROW_NAME: f32 = 120.0;

pub(super) fn sync_status(state: SyncState) -> kit::Status {
    kit::Status::of(&view::sync_status(state))
}

/// Underlined words in a row with a press of their own, which does not reach the row.
fn pressed_words(
    words: gpui::Stateful<gpui::Div>,
    name: String,
    hint: String,
    press: super::OnClick,
) -> impl IntoElement {
    let words = kit::row_control(words.underline())
        .min_h(theme::MIN_TARGET)
        .min_w(theme::MIN_TARGET)
        .cursor_pointer()
        .on_click(press)
        .with_tooltip(hint);
    kit::named_target(words, gpui::Role::Button, name)
}

/// A press on it does nothing, also to the row.
fn still<E: InteractiveElement + Styled>(element: E) -> E {
    kit::row_control(element)
        .min_h(theme::MIN_TARGET)
        .cursor_default()
}

fn side_mark(side: &str, size: f32) -> gpui::Div {
    let c = colors().side;
    let mark = div().size(px(size)).flex_none();
    match side {
        "party" => mark.bg(c.party),
        "enemies" => mark.child(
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
                        window.paint_path(path, c.enemies);
                    }
                },
            )
            .size_full(),
        ),
        _ => mark.rounded_full().bg(c.other),
    }
}

/// The type and the row heights of a list that has the room for each row in two lines: the states
/// under the name. Then the type can grow and no name loses its width to the states.
const ROOMY: [(RunScale, f32, f32); 2] = [
    (theme::RUN_LARGE, 72.0, 84.0),
    (theme::RUN_REGULAR, 60.0, 64.0),
];

/// The heights that the rows of a list can have in its room.
#[derive(Clone, Copy)]
struct Heights {
    room: f32,
    floor: f32,
    top: f32,
}

impl Heights {
    /// A row that opens counts as a part of a row.
    fn of(self, count: f32) -> f32 {
        ((self.room - 2.0) / count.max(1.0)).clamp(self.floor, self.top)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub(super) height: f32,
    heights: Heights,
    /// The rows that the heights have room for, also when fewer are left.
    most: f32,
    /// The states and the result have a line each.
    stacked: bool,
    /// The [`tools`] stand at the end of the states, because the names need the room beside the HP.
    low: bool,
    pub(super) scale: RunScale,
    aiming: bool,
    beside: bool,
    line: f32,
    picture: f32,
    name: f32,
    ac: f32,
    perception: f32,
    hp: f32,
    sync_off: Option<&'static str>,
    states: f32,
}

impl Plan {
    pub(super) fn new(run: &Run, order: &[usize], width: f32, room: f32, window: &Window) -> Self {
        // The results keep the smaller rows, so the rewards stand higher on the page.
        let ended = run.ended();
        let rows = if ended { 0 } else { run.page.most_rows } as f32;
        let count = rows.max(order.len() as f32).max(1.0);
        let wide = width >= WIDE;
        // A sheet update and its sync alert can stand below a refusal. Budget both
        // before they arrive so the next target stays under the pointer. A narrow
        // summary can put its Log action on another line.
        let sheets = !ended
            && (run.connected || run.simulate_connection)
            && !run.linked_participants().is_empty();
        let extra = if sheets {
            let lines = if px(width) < super::header::NARROW {
                3.
            } else {
                2.
            };
            f32::from(Density::Read.control()) * lines
        } else {
            0.
        };
        let available = room - extra;
        let tight = 52.0 * count > available;
        let roomy = ROOMY
            .into_iter()
            .filter(|_| !ended)
            .filter(|(scale, floor, _)| floor * count <= room && width >= scale.max_width - 120.0)
            // The same type still fits when the rows give up a little padding.
            .map(|(scale, floor, top)| (scale, floor - f32::from(theme::XS), top))
            .find(|(_, floor, _)| floor * count <= available);
        let beside = roomy.is_none() && (wide || (tight && (width >= 560.0 || count >= 10.0)));
        let (floor, top) = match (roomy, beside, wide) {
            (Some((_, floor, top)), ..) => (floor, top),
            (_, false, _) => (52.0, 52.0),
            (_, true, true) => (32.0, 68.0),
            (_, true, false) => (28.0, 52.0),
        };
        let heights = Heights {
            room: available,
            floor,
            top,
        };
        let height = heights.of(count);
        let scale = match roomy {
            Some((scale, ..)) => scale,
            None if wide && height >= 42.0 => theme::RUN_REGULAR,
            None => theme::RUN_COMPACT,
        };
        let line = f32::from(LINE).max(scale.hp * 1.2);
        let picture = match roomy {
            Some(_) => line - 2.0,
            None if wide => 24.0,
            None => 17.0,
        };
        let hp = match width {
            _ if wide || roomy.is_some() => scale.hp * 6.8,
            610.0.. => 130.0,
            560.0.. => 108.0,
            _ => 100.0,
        };
        let people = run.rows();
        // The largest change of a creature has its room, so no change of HP moves a column. In one
        // line, a wide change takes its room from the states of its own row.
        let most = order.iter().filter(|_| !beside).map(|&index| {
            let most = Reading::most(&people[index]);
            f32::from(most.width(scale, true, window)) + f32::from(theme::S)
        });
        let hp = most.fold(hp, f32::max);
        let aiming = order.iter().any(|&index| run.row_chance(index).is_some());
        let known = order
            .iter()
            .filter(|&&i| perception(&people[i]).is_some())
            .count();
        let narrow = beside && width < 560.0;
        let ac = match narrow {
            true => 30.0,
            false if wide || roomy.is_some() => 54.0,
            false => 38.0,
        };
        let perception = if !aiming && (known == 0 || (narrow && known * 2 < order.len())) {
            0.0
        } else if wide || roomy.is_some() {
            52.0
        } else {
            36.0
        };
        let free = width - NAME_LEFT - scale.name * 0.7 - picture - ac - perception - hp;
        let limit = f32::from(NAME_LIMIT);
        let need = order.iter().map(|&index| {
            let name = people[index].shown_name();
            f32::from(measure::width_at(window, Type::Name, px(scale.name), &name)).ceil() + 8.0
        });
        let need = Vec::from_iter(need);
        // A narrow roster shows the names of usual length whole before the states get more. Only what
        // waits for the DM comes before the end of a name.
        let usual = need.iter().copied().filter(|need| *need <= NARROW_NAME);
        let usual = usual.fold(72.0, f32::max);
        let need = need.into_iter().fold(0.0, f32::max);
        // The menu of a row stands beside its numbers and its states, never on them.
        let low = !ended && !beside && free - need < TOOLS;
        let end = match ended {
            true => f32::from(theme::S),
            false if low => 0.0,
            false => TOOLS,
        };
        let free = free - end;
        let name = if beside {
            let (mut waits, mut states) = (0.0, STATES);
            for &index in order {
                let widths = States::measured(run, index).widths(scale, window);
                waits = f32::max(waits, f32::from(widths.waits));
                // Wide HP leaves too little room for the count. The last change of HP is not in it, so
                // a hit moves names only when it takes temporary HP.
                if widths.counted > px(0.0) {
                    let rest = Reading::at_rest(&people[index]).column(scale, window);
                    waits = waits.max(f32::from(widths.counted) + rest - hp);
                }
                states = f32::max(states, f32::from(widths.all));
            }
            let name = if narrow {
                need.min((free - states).max(usual))
            } else {
                let name = (free * 0.55).min(free - 176.0).max(need);
                name.min(limit).min(free - 128.0)
            };
            name.min(free - waits.ceil()).max(72.0)
        } else {
            free.min(limit)
        };
        // Keep the sync state beside HP. A permanent message below the roster would hide a row.
        let sync_off = (!ended && run.party_sync_off()).then(|| {
            let full = super::header::COMBAT_SYNC_OFF;
            let need = measure::width(window, Type::Small, full) + theme::XL + theme::S;
            if beside && px(hp) < need {
                view::sync_status(SyncState::Off).word
            } else {
                full
            }
        });
        Self {
            height,
            heights,
            most: rows,
            stacked: beside && height >= 52.0,
            low,
            scale,
            aiming,
            beside,
            line,
            picture,
            name,
            ac,
            perception,
            hp,
            sync_off,
            states: if beside { (free - name).max(0.0) } else { 0.0 },
        }
    }

    fn slot(&self) -> f32 {
        self.scale.name * 0.7 + self.picture
    }

    /// What the HP of this row takes from its states, or leaves to them, and the room of its states.
    fn room(&self, run: &Run, index: usize, window: &Window) -> (f32, f32) {
        if !self.beside {
            let tools = if self.low { TOOLS } else { 0.0 };
            let room = self.name + self.ac + self.perception + self.hp - tools;
            return (0.0, room);
        }
        let hp = Reading::of(run, index).column(self.scale, window);
        let own = States::measured(run, index).widths(self.scale, window).own;
        let least = (self.states - f32::from(own)).min(0.0);
        let more = (hp - self.hp).clamp(least, self.states);
        (more, self.states - more)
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
        let (known, hint) = if self.aiming {
            ("HIT", "Chance to hit")
        } else {
            ("PP", "Passive Perception")
        };
        let hp = kit::h_flex()
            .w(px(self.hp))
            .flex_none()
            .when(!self.beside, |hp| hp.flex_1())
            .gap(theme::XS)
            .child(kit::text(Type::Label, colors().muted, "HP"))
            .children(
                self.sync_off
                    .map(|word| kit::text::one_line(Type::Small, colors().sync.off, word)),
            );
        kit::h_flex()
            .flex_none()
            .h(LINE)
            .border_b(theme::HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .child(div().w(LINE))
            .child(label(NAME_LEFT + self.slot() - 26.0, "INIT".into()))
            .child(label(self.name, format!("NAME · {count}")))
            .child(label(self.ac, "AC".into()))
            .when(self.perception > 0.0, |row| {
                row.child(
                    label(self.perception, known.into())
                        .id("run-pp")
                        .with_tooltip(hint),
                )
            })
            .child(hp)
            .when(self.beside, |row| {
                // The heading has no row menu or half mark at its right edge.
                row.child(
                    kit::text::one_line(Type::Label, colors().muted, "STATES")
                        .flex_1()
                        .min_w_0(),
                )
            })
    }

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
        let key = |index: usize| run.rows()[index].key.clone();
        let entries = if live {
            let keys = order.iter().map(|&index| key(index));
            motion::entries("run-roster-entries", run.id(), keys, window, cx)
        } else {
            vec![motion::Entry::REST; order.len()]
        };
        let open: f32 = entries.iter().map(|entry| entry.open).sum();
        let height = self.heights.of(open.max(self.most));
        let plan = Self { height, ..*self };
        let mut end = 0.0;
        let place = |entry: &motion::Entry| {
            let top = end;
            end += height * entry.open;
            (top, end)
        };
        let places: Vec<_> = entries.iter().map(place).collect();
        let band = live.then(|| turn_band(run, order, &places, height, window, cx));
        let band = band.flatten();
        let look = Look {
            live,
            band: band.is_none(),
        };
        let rows = kit::placed_rows(&places, handle, view, |at| {
            let row = row(root, run, order[at], &plan, look, window, cx);
            let entry = entries[at];
            if entry == motion::Entry::REST {
                return row;
            }
            // The turn and the selection keep their own colour.
            let own = run.current() == Some(order[at]) || run.is_target(order[at]);
            let strength = if own { 0.0 } else { 0.11 * entry.tint };
            // The words come when most of the row is open, so none of them stands cut.
            let words = (2.0 * entry.open - 1.0).max(0.0);
            let opening = div().flex_none().w_full().h(px(height * entry.open));
            opening
                .when(entry.open < 1.0, |row| row.overflow_hidden())
                .bg(colors().result.success.opacity(strength))
                .child(div().opacity(words).child(row))
                .into_any_element()
        });
        // The list has its last length at once, so a scroll to a row lands where the row will be.
        div()
            .relative()
            .w_full()
            .min_h(px(self.height * order.len() as f32))
            .children(band)
            .child(rows)
            .into_any_element()
    }
}

/// How a row draws in this frame.
#[derive(Clone, Copy)]
struct Look {
    live: bool,
    /// The row of the current turn has its own band. Not while the band is on its way.
    band: bool,
}

fn current_band<E: Styled + ParentElement>(place: E) -> E {
    let bar = div().absolute().left_0().top_0().w(TURN_BAR).h_full();
    place
        .bg(colors().current_row)
        .child(bar.bg(colors().turn.current))
}

fn selected_turn_mark() -> gpui::Div {
    kit::selected_mark().left(TURN_BAR + theme::XS / 2.0)
}

/// The band of the current turn on its way to its row. At a new round it comes in from above the
/// first row, and does not cross the whole list.
fn turn_band(
    run: &Run,
    order: &[usize],
    places: &[(f32, f32)],
    height: f32,
    window: &mut Window,
    cx: &mut gpui::App,
) -> Option<gpui::Div> {
    let current = run.current();
    let place = current.and_then(|row| order.iter().position(|index| *index == row));
    let place = place.map_or(0.0, |at| places[at].0);
    let round = run.state().round;
    let who = current.map(|row| run.rows()[row].key.clone());
    let drawn = motion::follow(
        "run-turn-band",
        &(run.id(), round, who),
        place,
        motion::Length::Quick,
        |(id, was, who), drawn| match who {
            Some(_) if *id != run.id() => place,
            Some(_) if round > *was => -height,
            Some(_) => drawn,
            None => place,
        },
        window,
        cx,
    );
    let moves = current.is_some() && drawn != place;
    moves.then(|| {
        let band = div().absolute().left_0().w_full();
        let band = current_band(band.top(px(drawn)).h(px(height)));
        let selected = current.is_some_and(|row| run.is_target(row));
        band.when(selected, |band| band.child(selected_turn_mark()))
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

/// The roster and the Fight tile keep the same mark with the HP number.
pub(crate) fn hp_mark(p: &Participant) -> Option<gpui::Div> {
    let (icon, word, color) = kit::hp::word(p.hp(), p.max_hp)?;
    Some(kit::target(
        kit::icon(icon, Type::Small, color),
        format!("{word} mark of {}", p.shown_name()),
    ))
}

fn bloodied(p: &Participant) -> bool {
    p.present && hp_state(p.hp(), p.max_hp) == HpState::Bloodied
}

/// The numbers of a creature's HP as a row and the head of the card show them.
struct Reading {
    hp: String,
    max: String,
    temp: i64,
    bloodied: bool,
    /// The mark of the last step: what it did to the HP, or that it put the row in the fight.
    change: Option<(Type, Hsla, String)>,
}

impl Reading {
    fn of(run: &Run, index: usize) -> Self {
        let c = colors();
        let p = &run.rows()[index];
        let new = run
            .just_joined(index)
            .then(|| (Type::Small, c.muted, "New".to_owned()));
        let change = new.or_else(|| {
            let change = run.hp_change(index)?;
            let color = match change < 0 {
                true => c.result.error,
                false => c.result.success,
            };
            Some((Type::Numeral, color, crate::design::signed(change)))
        });
        Self {
            hp: number(p.hp()),
            max: crate::design::fraction("", number(p.max_hp)),
            temp: p.temporary_hp,
            bloodied: bloodied(p),
            change,
        }
    }

    /// The widest numbers that one change gives this creature.
    fn most(p: &Participant) -> Self {
        let most = p.max_hp.max(p.hp());
        let change = most.map(|most| crate::design::signed(-most));
        Self {
            hp: number(most),
            max: crate::design::fraction("", number(p.max_hp)),
            temp: p.temporary_hp,
            // A hit that crosses half HP must not move the names.
            bloodied: p.present && p.max_hp.is_some_and(|max| max >= 2),
            change: change.map(|words| (Type::Numeral, colors().muted, words)),
        }
    }

    /// The widest numbers between two changes.
    fn at_rest(p: &Participant) -> Self {
        Self {
            change: None,
            ..Self::most(p)
        }
    }

    /// The column that the numbers and their bar need, with the space after them.
    fn column(&self, scale: RunScale, window: &Window) -> f32 {
        let reading = f32::from(self.width(scale, true, window) + theme::S);
        reading.max(scale.hp * HP_BAR + f32::from(theme::XS))
    }

    fn width(&self, scale: RunScale, short: bool, window: &Window) -> Pixels {
        let width = |ty, size: f32, words: &str| measure::width_at(window, ty, px(size), words);
        let temp = (self.temp > 0).then(|| {
            let words = kit::hp::temp_words(self.temp, !short);
            theme::XS + kit::measure::width(window, Type::Small, &words)
        });
        let change = self.change.as_ref();
        let change = change.map(|(ty, _, words)| theme::S + width(*ty, scale.hp * 0.8, words));
        let mark = self
            .bloodied
            .then(|| theme::XS + kit::measure::icon_width(window, Type::Small, icons::BLOODIED));
        // The bold numerals are the widest ones.
        width(Type::NumeralLarge, scale.hp, &self.hp)
            + width(Type::Numeral, scale.hp_max, &self.max)
            + mark.unwrap_or_default()
            + temp.unwrap_or_default()
            + change.unwrap_or_default()
    }
}

/// The width of the bar for each px of the current HP's type.
const HP_BAR: f32 = 3.1;

/// In a column of a set width, the temporary HP gives up its word before the last change goes.
pub(super) fn life(
    run: &Run,
    index: usize,
    scale: RunScale,
    column: Option<Pixels>,
    moving: Option<kit::hp::Moving>,
    window: &Window,
) -> gpui::Div {
    let c = colors();
    let p = &run.rows()[index];
    let current = run.current() == Some(index);
    let state = hp_state(p.hp(), p.max_hp);
    let out = run.state().sits_out(index);
    let (hp_type, hp_color) = if out {
        (Type::Numeral, c.participant.absent)
    } else if current || kit::hp::emphasize(state) {
        (Type::NumeralLarge, kit::hp::current_color(state))
    } else {
        (Type::Numeral, kit::hp::current_color(state))
    };
    let bar = px(scale.hp * HP_BAR);
    let bar = kit::hp::bar_moving(p.hp(), p.max_hp, p.temporary_hp, bar, moving);
    let mut reading = Reading::of(run, index);
    let fits = |reading: &Reading, short| {
        column.is_none_or(|room| reading.width(scale, short, window) <= room)
    };
    let whole = fits(&reading, false);
    if !whole && !fits(&reading, true) {
        reading.change = None;
    }
    let Reading {
        hp,
        max,
        bloodied,
        change,
        ..
    } = reading;
    let line = px(scale.hp);
    // Every part stands on the baseline of the current HP.
    let on = ((hp_type, scale.hp), line);
    let part = |ty, size, words| kit::hp::beside(window, on, (ty, size), words);
    let tint = moving.and_then(|moving| kit::hp::changed_tint(moving, scale.hp));
    let reading = kit::flex_row()
        .relative()
        .children(tint)
        .child(part(hp_type, scale.hp, kit::text(hp_type, hp_color, hp)))
        .child(part(
            Type::Numeral,
            scale.hp_max,
            kit::text(Type::Numeral, c.muted, max),
        ));
    kit::v_flex()
        .flex_none()
        .child(
            kit::flex_row()
                .child(reading)
                .children(
                    hp_mark(p)
                        .filter(|_| bloodied)
                        .map(|mark| kit::h_flex().h(line).ml(theme::XS).child(mark)),
                )
                .when(p.temporary_hp > 0, |line| {
                    let temp = kit::hp::temp(p.temporary_hp, whole).ml(theme::XS);
                    line.child(part(Type::Small, Type::Small.size(), temp))
                })
                .children(change.map(|(ty, color, words)| {
                    let text = kit::text(ty, color, words.clone()).ml(theme::S);
                    let text = part(ty, scale.hp * 0.8, text);
                    let of = if ty == Type::Numeral {
                        "HP for"
                    } else {
                        "in the fight:"
                    };
                    kit::target(text, format!("{words} {of} {}", p.shown_name()))
                })),
        )
        .child(bar)
}

/// A room for states that keeps only the marks of HP and concentration beside the conditions.
const NARROW: Pixels = px(152.0);

type Press = Box<dyn Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>)>;

/// The footer can show only one alert. Each affected row opens its own sheet.
fn sync_review(state: SyncState, p: &Participant) -> Option<(&'static str, Press)> {
    let key = p.key.clone();
    match state {
        SyncState::Conflict => Some((
            "Review conflict",
            Box::new(move |root, _, _, _| super::review_conflict(root, Some(&key))),
        )),
        SyncState::Error => Some((
            "Review sync error",
            Box::new(move |root, _, _, _| super::review(root, |run| run.review_error(Some(&key)))),
        )),
        _ => None,
    }
}

#[derive(Default)]
struct Part {
    icon: gpui::SharedString,
    words: String,
    /// What stays of the words in a narrow row.
    short: Option<String>,
    /// Replaces a whole plain condition, including its level, if that avoids a count.
    compact_condition: Option<String>,
    /// The HP number, the due save or the card of the action says it too, so it goes first.
    said: bool,
    color: Hsla,
    press: Option<(String, Press)>,
    gives: bool,
    /// The press opens the rule's card here.
    card: Option<ElementId>,
    joined: bool,
    /// A saved death count can give way to the failed count that precedes it.
    secondary_count: bool,
    /// It belongs to `Save? Failed · Saved`. A press between the answers does not reach the row, and
    /// a double click is one act.
    ruling: bool,
}

fn part(words: impl Into<String>, color: Hsla) -> Part {
    Part {
        words: words.into(),
        color,
        ..Part::default()
    }
}

impl Part {
    fn icon(self, icon: impl Into<gpui::SharedString>) -> Self {
        let icon = icon.into();
        Self { icon, ..self }
    }

    fn press(
        self,
        name: String,
        act: impl Fn(&mut SplatRoot, usize, &mut Window, &mut Context<SplatRoot>) + 'static,
    ) -> Self {
        let press = Some((name, Box::new(act) as Press));
        Self { press, ..self }
    }

    fn act(self, name: String, act: impl Fn(&mut Run, usize) + 'static) -> Self {
        self.press(name, in_row(act))
    }

    fn menu(self, name: String, p: &Participant) -> Self {
        let menu = row_menu_id(&p.key);
        self.press(name, move |_, _, window, cx| {
            kit::menu::open_popup(menu.clone(), window, cx);
        })
    }

    fn shown(&self) -> String {
        format!("{} {}", self.icon, self.words).trim().to_owned()
    }

    fn shorten(&mut self) {
        if let Some(short) = self.short.take() {
            self.words = short;
        }
    }

    /// With the dot after it.
    fn width(&self, scale: RunScale, window: &Window) -> Pixels {
        self.width_as(&self.shown(), scale, window)
    }

    /// The least room: its icon alone.
    fn icon_width(&self, scale: RunScale, window: &Window) -> Pixels {
        self.width_as(&self.icon, scale, window)
    }

    fn width_as(&self, words: &str, scale: RunScale, window: &Window) -> Pixels {
        let words = measure::width_at(window, Type::Body, px(scale.condition), words);
        let least = self.press.as_ref().map_or(px(0.0), |_| theme::MIN_TARGET);
        // Each text on screen starts at a full pixel.
        words.max(least).ceil() + dot(scale, window)
    }
}

/// The room for the states of a row in a narrow roster.
struct Widths {
    /// What waits for the DM.
    waits: Pixels,
    /// The same with a count of the rest.
    counted: Pixels,
    /// All the short words, without the HP word. What does not wait has 92 px at most, and the note
    /// its icon.
    all: Pixels,
    /// The same, plus room for a second condition or words of the note beside this row's HP.
    own: Pixels,
}

/// The states that always show, the conditions, the DM's note, whose icon has its room after them, one
/// condition and the count, and the facts that show when there is room.
#[derive(Default)]
pub(super) struct States {
    /// The HP number already carries this mark. Keep its word for speech, hints and setup details.
    by_hp: Option<Part>,
    first: Vec<Part>,
    conditions: Vec<Vec<Part>>,
    note: Option<Part>,
    last: Vec<Part>,
    /// A press on the row makes it a target.
    aimed: bool,
    /// The row shows the last change of its HP.
    struck: bool,
}

impl States {
    pub(super) fn new(run: &Run, index: usize) -> Self {
        Self::with_answers(run, index, run.save_open(index))
    }

    /// Replacing the answers with a result must not move the name, AC or HP columns.
    fn measured(run: &Run, index: usize) -> Self {
        let reserve = run.save_caster().is_some() && run.is_target(index);
        Self::with_answers(run, index, reserve)
    }

    fn with_answers(run: &Run, index: usize, answers: bool) -> Self {
        let c = colors();
        let p = &run.rows()[index];
        let who = p.shown_name();
        let mut by_hp = None;
        let mut first = Vec::new();
        let mut last = Vec::new();
        let out = run.state().sits_out(index);
        if !p.present {
            first.push(part("Absent", c.muted).icon(icons::ABSENT));
        } else {
            let hp = hp_word(p.hp(), p.max_hp);
            let hp = hp.map(|(icon, word, color)| {
                let color = if out { c.muted } else { theme::color(color) };
                Part {
                    said: true,
                    ..part(word, color).icon(icon)
                }
            });
            if bloodied(p) {
                by_hp = hp;
            } else {
                first.extend(hp);
            }
            if p.initiative.is_none() && run.state().phase != Phase::Setup {
                let name = format!("No initiative for {who}");
                first.push(part("No initiative", c.accent).act(name, Run::open_initiative));
            }
        }
        if !["party", "enemies"].contains(&p.side.as_str()) {
            let side = crate::design::reader::human_label(&p.side);
            last.push(part(side, c.side.other));
        }
        if p.npc_identity() && p.named_stat_block() {
            last.push(part(format!("as {}", p.definition.name), c.muted));
        }
        let count = p.stat_change_rows().len();
        if let Some(changes) = p.changes.as_ref().filter(|_| count > 0) {
            let words = match count {
                1 => changes
                    .overrides
                    .table_bonuses(&changes.base)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "Changed".to_owned()),
                _ => crate::design::count(count, "change", "changes"),
            };
            let part = part(words.clone(), c.participant.changed).icon(icons::CHANGED);
            last.push(part.act(words, |run, index| {
                run.inspect_record(index, RowFocus::Changes);
            }));
        }
        if p.loot_ready() {
            last.push(part("Loot", c.accent).icon(icons::LOOT));
        }
        if let Some(state) = run.row_sync_word(index) {
            let status = sync_status(state);
            let mut sync = part(status.word.to_string(), status.color).icon(status.icon);
            if let Some((label, press)) = sync_review(state, p) {
                sync.short = (state == SyncState::Error).then(|| "Error".into());
                sync.press = Some((format!("{label} for {who}"), press));
                first.push(sync);
            } else {
                last.push(sync);
            }
        }
        let conc = c.participant.concentrating;
        let concentrates = Part {
            short: Some("Conc.".into()),
            ..part("Concentrating", conc).icon(icons::CONCENTRATING)
        };
        let mut concentrates = p.concentrates().then_some(concentrates);
        if let Some(dc) = run.conc_save_dc(index) {
            // The save has the mark, and says enough when the word goes.
            let word = |part| Part {
                said: true,
                icon: "".into(),
                ..part
            };
            first.extend(concentrates.take().map(word));
            let part = Part {
                short: Some(format!("DC {dc}")),
                ..part(format!("Save DC {dc}"), conc).icon(icons::CONCENTRATING)
            };
            first.push(
                match run.conc_save_bonus(index).map(crate::design::signed) {
                    Some(bonus) => part.act(
                        format!("Roll the concentration save of {who} ({bonus})"),
                        Run::roll_conc_save,
                    ),
                    None => part.menu(format!("Record the concentration save of {who}"), p),
                },
            );
        }
        if answers {
            // The question goes first where there is no room: the answers have presses.
            let asks = Part {
                said: true,
                ruling: true,
                ..part("Save?", c.text)
            };
            first.push(asks);
            for (at, (words, made)) in SAVES.into_iter().enumerate() {
                let name = format!("{words}: the save of {who}");
                let answer = Part {
                    joined: at == 0,
                    ruling: true,
                    ..part(words, c.accent)
                };
                first.push(answer.act(name, move |run, index| {
                    run.row_choice(index, RowChoice::Save(made));
                }));
            }
        }
        if let Some(words) = run.unapplied(index) {
            let part = Part {
                short: Some(format!("Apply {}", words.replace(" damage", ""))),
                ..part(format!("Apply {words}"), c.result.warning)
            };
            first.push(part.act(format!("Apply {words} to {who}"), |run, index| {
                run.request_unapplied(Some(index), true);
            }));
        }
        if let Some(words) = run.incomplete(index) {
            let part = Part {
                short: Some("Check".into()),
                ..part(format!("Check {words}"), c.result.warning)
            };
            first.push(part.menu(format!("Check {words} for {who}"), p));
        }
        if let Some(words) = run.unruled(index) {
            let part = Part {
                short: Some(format!("Save: {}", words.replace(" damage", ""))),
                ..part(format!("Save needed: {words}"), c.result.warning)
            };
            first.push(part.menu(format!("Decide {words} to {who}"), p));
        }
        if run.failure_due(index) {
            let part = Part {
                short: Some("1 failed?".into()),
                ..part("Mark 1 failed save", c.result.warning)
            };
            let name = format!("Mark 1 failed death save for {who}");
            first.push(part.act(name, Run::mark_failure));
        }
        if p.shows_death_saves() && p.failures == 3 {
            first.push(part("Dead", c.hp.zero).icon(icons::CLOSE));
        } else if p.shows_death_saves() && p.successes == 3 {
            first.push(part("Stable", c.text).icon(icons::OK));
        } else if p.shows_death_saves() && (p.successes, p.failures) != (0, 0) {
            let count = |icon, count: u8, words| Part {
                short: Some(count.to_string()),
                ..part(format!("{count} {words}"), c.hp.zero).icon(icon)
            };
            first.push(count(icons::CLOSE, p.failures, "failed"));
            first.push(Part {
                joined: true,
                secondary_count: p.failures > 0,
                ..count(icons::OK, p.successes, "saved")
            });
        }
        // What waits for the DM comes before it.
        first.extend(concentrates);
        let turn = run.current() == Some(index);
        let mut shown: Vec<&Condition> = p.conditions.iter().collect();
        shown.retain(|condition| {
            let unused = matches!(condition, Condition::Effect(effect) if effect.from.is_some()
                && matches!(effect.time, Time::Uses { left, uses } if left == uses));
            run.state().phase != Phase::Running || !unused
        });
        shown.sort_by_key(|condition| {
            let effect = condition.is_effect();
            (
                !effect,
                effect && turn && !condition.due(),
                effect && condition.count().is_none(),
            )
        });
        let conditions = shown
            .into_iter()
            .map(|shown| condition_parts(p, shown, effect::rolled_now(run.state(), index, shown)));
        let conditions = Vec::from_iter(conditions);
        let note = p.note_line().map(|words| {
            let part = Part {
                gives: true,
                short: Some(String::new()),
                ..part(words, c.text).icon(icons::NOTES)
            };
            part.act(format!("Read the note on {who}"), |run, index| {
                run.inspect_record(index, RowFocus::Note);
            })
        });
        let mut states = Self {
            by_hp,
            first,
            conditions,
            note,
            last,
            aimed: run.aims(index),
            struck: run.hp_change(index).is_some(),
        };
        // While an action waits for its target, these words are a part of the target.
        if states.aimed {
            let words = states.conditions.iter_mut().flatten();
            let words = words.chain(&mut states.note).chain(&mut states.last);
            words.for_each(|part| part.press = None);
        }
        states
    }

    /// The concentration, the conditions and the effects, for the head of the card.
    pub(super) fn of_head(run: &Run, index: usize) -> Vec<(String, Hsla)> {
        let conc = colors().participant.concentrating;
        let conc = ("Concentrating".to_owned(), conc);
        let conc = run.rows()[index].concentrates().then_some(conc);
        let Self { conditions, .. } = Self::new(run, index);
        let only = Self {
            conditions,
            ..Self::default()
        };
        conc.into_iter().chain(only.colored()).collect()
    }

    pub(super) fn colored(self) -> impl Iterator<Item = (String, Hsla)> {
        let whole = |parts: Vec<Part>| {
            let color = parts.first()?.color;
            let mut words = String::new();
            for part in parts {
                let dot = if part.joined { " " } else { " · " };
                words.push_str(if words.is_empty() { "" } else { dot });
                words.push_str(&part.words);
            }
            Some((words, color))
        };
        let one = |part: Part| (part.words, part.color);
        let words = self.by_hp.into_iter().chain(self.first).map(one);
        let words = words.chain(self.conditions.into_iter().filter_map(whole));
        let words = words.chain(self.note.into_iter().map(one));
        words.chain(self.last.into_iter().map(one))
    }

    /// The widest number that the count of what does not show can have.
    fn most_hidden(&self) -> usize {
        match self.first.len() + self.conditions.len() {
            0..=9 => 9,
            _ => 99,
        }
    }

    fn widths(mut self, scale: RunScale, window: &Window) -> Widths {
        // `fitted` counts what the numbers say too.
        let count = format!("+{}", self.most_hidden());
        self.first.retain(|part| !part.said);
        self.first.iter_mut().for_each(Part::shorten);
        let conditions = self.conditions.iter_mut().flatten();
        conditions.for_each(Part::shorten);
        let sum = |sum: Pixels, part: &Part| sum + part.width(scale, window);
        let waits = self.first.iter().filter(|part| part.press.is_some());
        let waits = waits.fold(px(0.0), sum);
        let parts = self.first.iter().chain(self.conditions.iter().flatten());
        let all = parts.fold(-dot(scale, window), sum);
        // The column stays put. On this row the space after its HP can fit another condition.
        let pair = self.first.len() + self.conditions.len() > 1
            && self
                .conditions
                .iter()
                .any(|group| group[0].compact_condition.is_some());
        let extra = if pair { all } else { px(0.0) };
        let count = measure::width_at(window, Type::Body, px(scale.condition), &count);
        let counted = all.min(waits + count.max(theme::MIN_TARGET).ceil());
        let note = self.note.iter().map(|note| note.icon_width(scale, window));
        let all = note.fold(all.min(counted.max(px(92.0))), |all, note| all + note);
        let own = match self.note {
            Some(_) => all.max(px(92.0)),
            None => all,
        };
        // Alone it has no dot after it.
        let waits = (waits - dot(scale, window)).max(px(0.0));
        Widths {
            waits,
            counted,
            all,
            own: own.max(extra),
        }
    }

    /// What gives way in a row with little room, the first one first: the facts at the end and the
    /// words of the note, the conditions after the first (they go into a count), the result of a
    /// roll ([`row`] takes it out), the mark of the note, the first condition, what waits for the DM
    /// (it goes into the count too). A row always has the count of what does not show. Only
    /// while it shows a change of its HP does the one thing that waits stand without the count.
    /// [`Plan`] gives the HP its room before all of them, and cuts the end of a name only for what
    /// waits. The other states take the room that the HP of its own row leaves.
    ///
    /// Returns the parts that fit, whether they are all of the words, and how many of these have no
    /// room: something that waits, the first condition, the count, the mark of the note. A part of
    /// `first` with a press waits.
    fn fitted(
        mut self,
        p: &Participant,
        room: Pixels,
        scale: RunScale,
        window: &Window,
    ) -> (Vec<Part>, bool, usize) {
        let aimed = self.aimed;
        // The count of what waits is a target also in a row that is one.
        let most = self.most_hidden();
        let asks = self.first.iter().any(|part| part.press.is_some());
        let sum = |parts: &[Part]| {
            let parts = parts.iter().map(|part| part.width(scale, window));
            parts.fold(px(0.0), |sum, part| sum + part)
        };
        let more = |hidden: usize, tight: bool, waits: bool| {
            let words = match tight {
                true => format!("+{hidden}"),
                false => format!("{hidden} more"),
            };
            let (part, who) = (part(words, colors().participant.condition), p.shown_name());
            // Only the menu of the row has the acts of what waits.
            match waits {
                true => part.menu(format!("More that waits for {who}: open its menu"), p),
                false if aimed => part,
                false => part.act(
                    format!("Read all conditions for {who}"),
                    Run::conditions_for,
                ),
            }
        };
        // The name of the first condition can be cut, down to a few letters.
        let spare =
            |group: &[Part]| (group[0].width(scale, window) - measure::FEW_LETTERS).max(px(0.0));
        let mut note = self.note;
        let icon = note.as_ref();
        let mut icon = icon.map_or(px(0.0), |note| note.icon_width(scale, window));
        // Each part pays for a dot, and the last one has none.
        let mut end = room - icon + dot(scale, window);
        let mut tight = room < NARROW;
        let all = self.conditions.iter().map(|group| sum(group));
        if tight && all.fold(sum(&self.first), |all, group| all + group) > end {
            let conditions = self.conditions.iter_mut().flatten();
            conditions.for_each(Part::shorten);
            // `spent` shows also where the name of the action has no room.
            for group in &mut self.conditions {
                if sum(group) - spare(group) > end {
                    group.retain(|part| !part.said);
                }
            }
        }
        let mut first = self.first;
        let least = self.conditions.first();
        let least = least.map_or(px(0.0), |group| sum(group).min(px(120.0)));
        let others = |tight| match self.conditions.len() {
            0 | 1 => px(0.0),
            _ => more(most, tight, asks).width(scale, window),
        };
        let wants = |first: &[Part], tight| sum(first) + least + others(tight) > end;
        let mut whole = true;
        if wants(&first, tight) {
            first.retain(|part| !part.said);
            whole = false;
        }
        for pressed in [false, true] {
            if wants(&first, tight) {
                let parts = first.iter_mut();
                let parts = parts.filter(|part| part.press.is_some() == pressed);
                parts.for_each(Part::shorten);
            }
        }
        tight |= wants(&first, tight);
        if wants(&first, tight) {
            first.retain(|part| !part.secondary_count);
        }
        // A mark never stands without its word: what does not fit is counted.
        let mut groups: Vec<Vec<Part>> = Vec::new();
        for part in first {
            match groups.last_mut().filter(|_| part.joined) {
                Some(group) => group.push(part),
                None => groups.push(vec![part]),
            }
        }
        let cuts = groups.len();
        groups.extend(self.conditions);
        let count = groups.len();
        let all = groups.iter().map(|group| sum(group));
        let mut all = all.fold(px(0.0), |a, b| a + b);
        // Try full names first. Only abbreviate when the row can show every state.
        if all > end && count > 1 {
            // Take the largest savings first, without changing the order of the rules.
            let mut savings = Vec::new();
            for (at, group) in groups.iter().enumerate().skip(cuts) {
                let title = &group[0];
                if let Some(short) = &title.compact_condition {
                    let saved = sum(group) - title.width_as(short, scale, window);
                    if saved > px(0.0) {
                        savings.push((saved, at));
                    }
                }
            }
            savings.sort_by(|a, b| f32::from(b.0).total_cmp(&f32::from(a.0)));
            let mut need = all;
            for (last, &(saved, _)) in savings.iter().enumerate() {
                need -= saved;
                if need <= end {
                    for &(_, at) in &savings[..=last] {
                        let group = &mut groups[at];
                        group[0].words = group[0].compact_condition.take().unwrap();
                        group.truncate(1);
                    }
                    all = need;
                    whole = false;
                    break;
                }
            }
        }
        let waits = |at: usize, group: &[Part]| at < cuts && group[0].press.is_some();
        let held = groups.iter().enumerate();
        let held = held.filter(|(at, group)| waits(*at, group));
        let mut held = held.fold(px(0.0), |held, (_, group)| held + sum(group));
        let mut lost = 0;
        // The icon of the note has its room after the states that always show, one condition and
        // the count of the rest.
        if note.is_some() {
            let always = groups[..cuts].iter().map(|group| sum(group));
            let always = always.fold(px(0.0), |a, b| a + b);
            let rest = match count - cuts > 1 {
                true => more(most, tight, asks).width(scale, window),
                false => px(0.0),
            };
            // A condition that is whole without the icon is not cut for it.
            let one = groups.get(cuts).map_or(px(0.0), |group| {
                let need = sum(group);
                let whole = always + need + rest <= end + icon;
                need - if whole { px(0.0) } else { spare(group) }
            });
            let least = always + one;
            if all.min(least + rest) > end {
                end += icon;
                (note, icon, whole) = (None, px(0.0), false);
                lost += 1;
            }
        }
        let counted = all > end;
        let (mut parts, mut free, mut hidden, mut waiting) = (Vec::new(), end, 0, 0);
        let mut cut_one = false;
        for (at, group) in groups.into_iter().enumerate() {
            let need = sum(&group);
            let waits = waits(at, &group);
            if waits {
                held -= need;
            }
            // Each group that shows leaves the room of the count of those that do not.
            let counts = counted && (hidden > 0 || at + 1 < count);
            let after = match counts {
                true => more(most, tight, asks).width(scale, window),
                false => px(0.0),
            };
            let after = if waits { after } else { after + held };
            let alone = self.struck && waits && waiting == 0 && held <= px(0.0);
            let fits = need + after <= free || (alone && need <= free);
            let cut = at == cuts && need - spare(&group) + after <= free;
            if (waits || (hidden == 0 && !cut_one)) && (fits || cut) {
                whole &= fits;
                // A cut name takes the room that the count leaves, so no other name stands with it.
                free = if fits { free - need } else { after };
                cut_one |= !fits;
                parts.extend(group);
            } else {
                hidden += 1;
                waiting += usize::from(waits);
                lost += usize::from(at == cuts);
            }
        }
        lost += waiting;
        let more = more(hidden, tight, waiting > 0);
        let need = more.width(scale, window);
        if hidden > 0 && need <= free {
            free -= need;
            parts.push(more);
        } else {
            lost += usize::from(hidden > 0);
        }
        // The facts have their room before the words of the note, and stand after them.
        let mut facts = Vec::new();
        for fact in self.last {
            let need = fact.width(scale, window);
            if need <= free {
                free -= need;
                facts.push(fact);
            } else {
                whole = false;
            }
        }
        if let Some(mut note) = note {
            let need = note.width(scale, window) - icon;
            if need <= free {
            } else if free >= measure::FEW_LETTERS {
                // Only the note gives room: a condition that fits stays whole.
                parts.iter_mut().for_each(|part| part.gives = false);
                whole = false;
            } else {
                note.shorten();
                note.gives = false;
                whole = false;
            }
            parts.push(note);
        }
        parts.extend(facts);
        (parts, whole && hidden == 0, lost)
    }
}

fn dot(scale: RunScale, window: &Window) -> Pixels {
    measure::width_at(window, Type::Body, px(scale.condition), " · ").ceil()
}

/// The recharge did not come back at this roll.
const STILL_SPENT: &str = "still spent";

/// Only bare rule names and levels have a short form. Keep any words the DM added.
fn compact_condition(base: &str, name: &str) -> Option<String> {
    if base == "Exhaustion"
        && let Some(level) = splat_content::combat::exhaustion_alone(name)
    {
        return Some(format!("Exh {level}"));
    }
    if !name.eq_ignore_ascii_case(base) {
        return None;
    }
    let short = match base {
        "Blinded" => "Blind",
        "Charmed" => "Charm",
        "Deafened" => "Deaf",
        "Exhaustion" => "Exh",
        "Frightened" => "Fright.",
        "Grappled" => "Grap.",
        "Incapacitated" => "Incap.",
        "Invisible" => "Invis.",
        "Paralyzed" => "Paral.",
        "Petrified" => "Petr.",
        "Poisoned" => "Pois.",
        "Restrained" => "Rstr.",
        "Stunned" => "Stun",
        "Unconscious" => "Uncon.",
        _ => return None,
    };
    Some(short.to_owned())
}

fn condition_parts(p: &Participant, condition: &Condition, rolled: bool) -> Vec<Part> {
    let c = colors();
    let (name, who) = (p.counter_label(condition), p.shown_name());
    let color = c.participant.condition;
    let count = match condition.time() {
        Some(Time::Recharge { spent: true, .. }) if rolled => Some(STILL_SPENT.to_owned()),
        Some(Time::Recharge { spent: false, .. }) if rolled => Some("recharged".to_owned()),
        _ => condition.count(),
    };
    let official = splat_content::combat::official_condition(&name);
    // The name can be cut. The level of Exhaustion never is.
    let level = name.strip_prefix("Exhaustion ").map(str::to_owned);
    let words = match (&count, &level) {
        (Some(_), _) => name.clone(),
        (None, Some(_)) => "Exhaustion".to_owned(),
        (None, None) => condition.words(),
    };
    let title = part(words.clone(), color);
    let title = if let Some(base) = official {
        let rule = name.clone();
        let card = named(format!("run-rule-{}-{base}", p.key));
        let at = card.clone();
        let title = title.press(format!("Rule: {name}"), move |root, index, window, cx| {
            show_rule(root, index, &rule, card.clone(), window, cx);
        });
        Part {
            card: Some(at),
            ..title
        }
    } else {
        title.act(words, Run::conditions_for)
    };
    let title = Part {
        gives: true,
        said: matches!(condition.time(), Some(Time::Recharge { spent: true, .. })),
        ..title
    };
    let Some(count) = count else {
        let title = Part {
            compact_condition: official.and_then(|base| compact_condition(base, &name)),
            ..title
        };
        let level = level.map(|level| Part {
            joined: true,
            ..part(level, color)
        });
        return [title].into_iter().chain(level).collect();
    };
    let rounds = matches!(condition.time(), Some(Time::Rounds { .. }));
    let joined = !rounds || count.starts_with(|c: char| c.is_ascii_digit());
    let count = Part {
        joined,
        short: (count == STILL_SPENT).then(|| "spent".to_owned()),
        ..part(count, color)
    };
    let shown = condition.clone();
    let command = move |command: fn(usize, usize) -> Command| {
        move |run: &mut Run, index: usize| run.on_condition(index, &shown, command)
    };
    let recharge = |row, at| Command::Counter(row, at, Move::Recharge);
    let count = match condition.time() {
        Some(Time::Rounds { left: 0, .. }) => Part {
            color: c.result.warning,
            ..count
        }
        .icon(icons::WARN)
        .act(format!("Remove {name}"), command(Command::RemoveCondition)),
        Some(Time::Uses { left: 0, .. }) => count.menu(
            format!("No use of {name} of {who} is left: open its menu"),
            p,
        ),
        Some(Time::Uses { .. }) => count.act(
            format!("Spend one use of {name} of {who}"),
            command(|row, at| Command::Counter(row, at, Move::Spend)),
        ),
        Some(Time::Recharge { spent: true, .. }) if condition.clock().is_some() => {
            count.menu(format!("{name} of {who} rolls by itself: open its menu"), p)
        }
        Some(Time::Recharge { spent: true, .. }) => count
            .icon(icons::DICE)
            .act(format!("Roll the recharge of {name}"), command(recharge)),
        Some(Time::Recharge { .. }) => count.act(format!("Mark {name} spent"), command(recharge)),
        _ => {
            let words = count.words.clone();
            count.act(words, Run::conditions_for)
        }
    };
    vec![title, count]
}

fn draw_states(
    p: &Participant,
    parts: Vec<Part>,
    scale: RunScale,
    live: bool,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let size = px(scale.condition);
    let mut line = kit::flex_row()
        .h(theme::MIN_TARGET)
        .whitespace_nowrap()
        .min_w_0()
        .overflow_hidden();
    for (at, part) in parts.into_iter().enumerate() {
        if at > 0 {
            let dot = if part.joined { "\u{a0}" } else { " ·\u{a0}" };
            let dot = kit::text(Type::Body, colors().muted, dot);
            let dot = dot.text_size(size).line_height(line_height).flex_none();
            line = line.child(if part.ruling { still(dot) } else { dot });
        }
        let words = part.shown();
        let element = kit::text(Type::Body, part.color, words.clone())
            .id(named(format!("run-row-{}-part-{at}", p.key)))
            .text_size(size)
            .line_height(line_height)
            .when(part.gives, |el| el.min_w_0().truncate())
            .when(!part.gives, |el| el.flex_none());
        let gives = part.gives;
        let card = part.card.as_ref();
        let card = card.and_then(|id| kit::link_card::pinned(id, window, cx));
        let Some((name, press)) = part.press.filter(|_| live) else {
            let element = if part.ruling { still(element) } else { element };
            line = line.child(kit::target(element, words));
            continue;
        };
        let press = on_row(cx, p, press);
        let press: super::OnClick = match part.ruling {
            // An answer, a result and the row itself come under one pointer in turn.
            true => Box::new(kit::once(press)),
            false => press,
        };
        let element = pressed_words(element, name.clone(), name, press);
        // Beside the words, so that it has neither their line nor their cut.
        let place = div().relative().child(element).children(card);
        line = line.child(match gives {
            true => place.min_w_0(),
            false => place.flex_none(),
        });
    }
    line
}

/// The rule as a small card at the row. The fight keeps the keyboard and its places.
fn show_rule(
    root: &mut SplatRoot,
    index: usize,
    name: &str,
    at: ElementId,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    let content = run.content.as_deref();
    let Some((title, text)) = content.and_then(|content| content.condition_text(name)) else {
        return run.conditions_for(index);
    };
    let rule = kit::link_card::Subject::Rule {
        name: title,
        text,
        more: format!("The menu of the row opens it in Lookup: Read {name}."),
    };
    kit::link_card::pin(at, rule, window, cx);
}

fn condition_rule(run: &Run, name: &str) -> Option<crate::lookup::EntryFile> {
    let content = run.content.as_deref()?;
    content.entry_file(content.condition_rule(name)?)
}

fn row_name(run: &Run, index: usize, states: &[String]) -> String {
    let p = &run.rows()[index];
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
    let chance = run.row_chance(index);
    parts.extend(chance.map(|chance| format!("{chance} to hit")));
    if run.current() == Some(index) {
        parts.push("Current turn".into());
    } else if run.next_up() == Some(index) {
        parts.push("Next up".into());
    }
    parts.extend_from_slice(states);
    parts.join(", ")
}

fn half_mark(run: &Run, index: usize, cx: &mut Context<SplatRoot>) -> kit::IconButton {
    let p = &run.rows()[index];
    let half = run.takes_half(index);
    let action = if half {
        "Half damage, rounded down. Press for full damage"
    } else {
        "Press for half damage, rounded down"
    };
    let key = RunKey::Half;
    let key = if key.matches(run, view::FightAction::Half(index)) {
        format!(" ({})", key.label())
    } else {
        String::new()
    };
    let id = named(format!("run-row-{}-half", p.key));
    kit::IconButton::new(id, "½", format!("Half damage for {}", p.name))
        .selected(half)
        .hint(format!("{action}{key}."))
        .on_click(on_row(cx, p, in_row(Run::toggle_half)))
}

/// The roster and the Fight tile read the same order. When a delayed creature is next again,
/// the current turn takes precedence.
pub(crate) fn turn_mark(run: &Run, index: usize, next: Option<usize>) -> Option<gpui::Div> {
    let c = colors().turn;
    let (mark, glyph, color) = if super::is_running(run) && run.current() == Some(index) {
        ("Turn", icons::MAJOR_EVENT, c.current)
    } else if next == Some(index) {
        ("Next", icons::NEXT, c.next)
    } else {
        return None;
    };
    let name = run.rows()[index].shown_name();
    Some(kit::target(
        kit::icon(glyph, Type::Strong, color),
        format!("{mark} mark of {name}"),
    ))
}

fn initiative(
    run: &Run,
    index: usize,
    plan: &Plan,
    live: bool,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let p = &run.rows()[index];
    let current = live && run.current() == Some(index);
    let place = div()
        .relative()
        .w(INITIATIVE_FIELD)
        .h(px(plan.line))
        .flex_none();
    if live && run.page.inline_total(index) {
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
        let top = (px(plan.line) - Density::Read.control()) / 2.0;
        let field = super::run_field(field)
            .absolute()
            .left_0()
            .top(top)
            .w_full();
        return place.child(field).into_any_element();
    }
    let mark = turn_mark(run, index, run.next_up());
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
        .on_click(on_row(cx, p, in_row(Run::open_initiative)))
        .with_tooltip("Change initiative");
    let name = format!("Change initiative for {}", p.name);
    kit::named_target(column, gpui::Role::Button, name).into_any_element()
}

fn identity(root: &SplatRoot, run: &Run, index: usize, plan: &Plan) -> gpui::Div {
    let p = &run.rows()[index];
    let art = run.row_art(&root.ctx, p);
    let size = px(plan.picture);
    let out = run.state().sits_out(index);
    let picture =
        kit::portrait(art.as_deref(), &p.name, size).when(out, |circle| circle.opacity(0.5));
    let side = div()
        .w(px(plan.scale.name * 0.7))
        .child(side_mark(&p.side, plan.scale.name * 0.55));
    kit::h_flex()
        .w(px(plan.slot()))
        .h(px(plan.line))
        .flex_none()
        .child(kit::target(side, format!("Side mark of {}", p.name)))
        .child(picture)
}

/// What stands at the end of a row: the half mark of a target, or the button of the row's menu.
/// A row with no part in the action shows it under the pointer.
fn tools(
    run: &Run,
    index: usize,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<gpui::Div> {
    let p = &run.rows()[index];
    let selected = run.is_target(index);
    if run.page.inline_total(index) {
        return None;
    }
    if selected && run.can_toggle_half(index) {
        return Some(div().child(half_mark(run, index, cx)));
    }
    let opener = row_menu_id(&p.key);
    let id = named(format!("run-row-more-{}", p.key));
    let shown = p.shown_name();
    let armed = run.armed().filter(|armed| armed.actor == index);
    let shows = selected || armed.is_some() || kit::menu::is_open(&opener, window, cx);
    let hint = RunKey::row_menu_hint(run, index);
    let (button, hint) = match armed {
        Some(armed) => {
            let action = crate::rolls::link_label(&armed.link);
            let label = format!("Acting: {shown} · {action}");
            let spell = run.save_caster().is_some();
            let icon = if spell { icons::SPELL } else { icons::ATTACK };
            let hint = format!("{label}. {hint}");
            (kit::IconButton::new(id, icon, label), hint)
        }
        None => (kit::IconButton::more(id, &shown), hint),
    };
    let button = button
        .row_menu(&opener, window, cx)
        .hint(hint)
        .on_click(move |_, window, cx| {
            kit::menu::open_popup(opener.clone(), window, cx);
            cx.stop_propagation();
        });
    Some(match shows {
        true => div().child(button),
        false => button.on_row_hover(),
    })
}

fn row_result(run: &Run, index: usize, fits: impl Fn(&str, &str) -> bool) -> Option<String> {
    if run.page.inline_total(index) && Run::invalid_total(&run.total_text(index)) {
        return Some("Enter a whole number.".into());
    }
    // An open save has its two answers there.
    if run.row_chance(index).is_some() || run.save_open(index) {
        return None;
    }
    if let Some(words) = run.row_badge(index) {
        return Some(words);
    }
    let words = run.save_outcome(index)?;
    if run.conc_save_dc(index).is_some()
        && let RollLink::SaveDc { ability, .. } = &run.armed()?.link
    {
        let short = ability.chars().take(3).collect::<String>().to_uppercase();
        let named = format!("{short} {}", words.to_lowercase());
        if fits(&words, &named) {
            return Some(named);
        }
    }
    Some(words)
}

/// The whole ruling, also when only the row's hint has room for it.
fn describe_result(run: &Run, index: usize, words: String) -> String {
    if run.save_ruled(index)
        && let Some(RollLink::SaveDc {
            label, ability, dc, ..
        }) = run.armed().map(|it| &it.link)
    {
        return format!("{words} · {ability} save against {label}, DC {dc}");
    }
    words
}

/// On the line of the states, so that both stand on one baseline. The result of a save is a button
/// as wide as its words, which asks for the ruling again.
fn badge(
    run: &Run,
    index: usize,
    words: String,
    shown: String,
    live: bool,
    line: Pixels,
    cx: &Context<SplatRoot>,
) -> gpui::Div {
    let p = &run.rows()[index];
    let text = kit::text::one_line(Type::Small, colors().accent, shown);
    let line = text.line_height(line);
    let words = describe_result(run, index, words);
    let name = format!("{} · {words}", p.shown_name());
    let id = named(format!("run-row-roll-{}", p.key));
    if !(live && run.save_ruled(index)) {
        let badge = line.id(id);
        return div().child(kit::named_target(badge, gpui::Role::Label, name));
    }
    let ask = on_row(cx, p, in_row(Run::ask_again));
    let hint = format!("{words}\nClick to rule again.");
    let badge = div().id(id).min_w_0().child(line);
    let badge = pressed_words(badge, name, hint, Box::new(kit::once(ask)));
    kit::flex_row().min_w_0().child(badge)
}

fn row(
    root: &SplatRoot,
    run: &Run,
    index: usize,
    plan: &Plan,
    look: Look,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let live = look.live;
    let c = colors();
    let p = &run.rows()[index];
    let scale = plan.scale;
    let current = live && run.current() == Some(index);
    let selected = live && run.is_target(index);
    let shown = p.shown_name();
    let face = if current { Type::Name } else { Type::Body };
    let color = if current {
        c.turn.current
    } else if run.state().sits_out(index) {
        c.participant.absent
    } else {
        c.text
    };
    let words = measure::fit_name_at(
        window,
        face,
        px(scale.name),
        &shown,
        px(plan.name) - theme::S,
    );
    let mut cut = (words != shown).then(|| shown.clone());
    let name = kit::text::one_line(face, color, words)
        .text_size(px(scale.name))
        .line_height(px(scale.name * 1.25));
    let name = div()
        .w(px(plan.name))
        .flex_none()
        .child(kit::target(name, format!("Name of {shown}")));
    let cell = |width: f32, words| {
        let words = kit::text(Type::Numeral, c.muted, words);
        let words = words.text_size(px(scale.stat));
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
    let (more, room) = plan.room(run, index, window);
    let hp = px(plan.hp + more);
    let moving = live.then(|| {
        let id = format!("run-row-{}-hp", p.key);
        kit::hp::moving(&id, p.hp(), p.max_hp, window, cx)
    });
    let first = kit::h_flex()
        .h(px(plan.line))
        .pl(TURN_BAR + theme::XS)
        .child(initiative(run, index, plan, live, cx))
        .child(div().w(px(6.0)).flex_none())
        .child(identity(root, run, index, plan))
        .child(div().w(px(6.0)).flex_none())
        .child(name)
        .child(cell(plan.ac, number(p.armor_class)))
        .when(plan.perception > 0.0, |row| row.child(known))
        .child(
            div()
                .w(hp)
                .flex_none()
                .child(life(run, index, scale, Some(hp), moving, window)),
        );

    let stacked = plan.stacked;
    let room = px(room);
    let fitted = |room| States::new(run, index).fitted(p, room, scale, window);
    let width = |label: &str| measure::width(window, Type::Small, label);
    let reserve = |label: &str| (theme::S + width(label)).min(room * 0.5);
    let mut result = row_result(run, index, |short, named| {
        // A count can already stand for a condition. Only a further loss costs the ability.
        if stacked {
            width(named) <= room
        } else {
            let need = theme::S + width(named);
            need <= room * 0.5 && fitted(room - need).2 <= fitted(room - reserve(short)).2
        }
    });
    let words = States::new(run, index).colored();
    let mut state_words: Vec<String> = words.map(|(words, _)| words).collect();
    let beside = result.as_ref().filter(|_| !stacked);
    let mut taken = beside.map_or(px(0.0), |words| reserve(words));
    let (mut parts, mut whole, lost) = fitted(room - taken);
    // The result of a roll goes before the mark of the note, the first condition, the count and what
    // waits. The hint has it then.
    if lost > 0 && taken > px(0.0) {
        let (more, _, less) = fitted(room);
        if less < lost {
            (parts, taken, whole) = (more, px(0.0), false);
            state_words.extend(
                result
                    .take()
                    .map(|words| describe_result(run, index, words)),
            );
        }
    }
    if !whole {
        cut.get_or_insert_default()
            .push_str(&format!("\n{}", state_words.join(" · ")));
    }
    let ruled = live && run.ruled_by_dm(index);
    if ruled {
        cut.get_or_insert_default()
            .push_str("\nCtrl+click removes this target.");
    }
    let has_states = !parts.is_empty();
    let second_line = has_states || result.is_some();
    let line = if plan.beside {
        theme::MIN_TARGET
    } else {
        UNDER
    };
    let result = result.map(|words| {
        let free = if stacked || !has_states {
            room
        } else {
            let used = parts.iter().map(|part| part.width(scale, window));
            room - theme::S - used.fold(-dot(scale, window), |total, width| total + width)
        };
        let fits = |label: &str| measure::width(window, Type::Small, label).ceil() <= free;
        let shown = match run.save_preview(index) {
            Some((ruling, damage)) if !fits(&words) => {
                let short = ruling.map(|word| format!("{damage} · {word}"));
                short
                    .filter(|label| fits(label))
                    .unwrap_or_else(|| damage.to_string())
            }
            _ => words.clone(),
        };
        badge(run, index, words, shown, live, line, cx)
    });
    let states = has_states.then(|| draw_states(p, parts, scale, live, line, window, cx));
    let states = if stacked {
        kit::v_flex().children(states).children(result)
    } else {
        let result = result.map(|badge| div().min_w(taken - theme::S).flex_1().child(badge));
        kit::flex_row()
            .gap(theme::S)
            .h(theme::MIN_TARGET)
            .children(states)
            .children(result)
    };
    let words = states.w(room).overflow_hidden();
    let body = if plan.beside {
        kit::h_flex().size_full().child(first).child(words)
    } else {
        // The states stand close under their name. Their links start under the middle of the row,
        // which chooses the creature. The name keeps its line with no states too, so a state that
        // comes moves nothing.
        let left = px(NAME_LEFT + plan.slot());
        // What the row has more than its two lines goes above and below them.
        let more = ((plan.height - plan.line - f32::from(LINE)) / 2.0).max(0.0);
        let states = div().absolute().bottom(px(1.0 + more)).left_0().pl(left);
        let rows = kit::v_flex().relative().size_full();
        let first = rows.pt(px(4.0 + more)).child(first);
        first.children(second_line.then(|| states.child(words)))
    };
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
        .when(current && look.band, |row| row.map(current_band))
        .when(selected && current && look.band, |row| {
            row.child(selected_turn_mark())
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
        .when_some(cut, |row, words| row.with_tooltip(words.trim().to_owned()));
    let row = kit::named_target(row, gpui::Role::Group, row_name(run, index, &state_words));
    if !live {
        return row.into_any_element();
    }
    let menu_id = row_menu_id(&p.key);
    let opener = menu_id.clone();
    let pointer = match run.aims(index) {
        _ if ruled => gpui::CursorStyle::Arrow,
        true => gpui::CursorStyle::Crosshair,
        false => gpui::CursorStyle::PointingHand,
    };
    let on_click: fn(super::OnClick) -> super::OnClick = match run.save_caster() {
        Some(_) => |act| Box::new(kit::once(act)),
        None => |act| act,
    };
    let row = row
        .cursor(pointer)
        .aria_selected(selected)
        .on_click(on_click(on_row(cx, p, |root, index, window, cx| {
            let keys = window.modifiers();
            let click = match (keys.secondary(cx), keys.shift) {
                (true, _) => Some(crate::rolls::Mode::Disadvantage),
                (_, true) => Some(crate::rolls::Mode::Advantage),
                _ => None,
            };
            in_run(|run| {
                run.row_click(index, click);
                if run.page.panel == Panel::Conditions {
                    run.page.focus = Some(FocusTarget::Roster);
                }
            })(root);
        })))
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            kit::menu::open_popup(opener.clone(), window, cx);
        });
    let menu = row_menu(&menu_id, run, index, window, cx);
    let tools = tools(run, index, window, cx).map(|tools| {
        let place = kit::h_flex().absolute().right_0().bottom_0();
        let place = match plan.low {
            true => place.h(theme::MIN_TARGET),
            false => place.h_full(),
        };
        place.child(kit::row_control(tools))
    });
    kit::menu::shows_on_hover(kit::v_flex())
        .w_full()
        .flex_none()
        .relative()
        .child(kit::target(row, p.name.clone()))
        .children(tools)
        .children(menu)
        .into_any_element()
}

// A menu has the keyboard. Its row can also differ from the one that page keys act on.
pub(super) fn remove_item() -> kit::MenuItem {
    kit::MenuItem::new("Remove from fight")
        .removal()
        .rule_before()
        .detail("The Log keeps its lines")
}

pub(super) fn row_menu_id(key: &str) -> ElementId {
    named(format!("run-row-menu-{key}"))
}

/// The run retains the sheet it used, including when the campaign file has since moved.
pub(super) fn player_sheet(p: &Participant) -> Option<String> {
    crate::encounter_run::is_player(p)
        .then(|| format!("{} · {}", p.shown_name(), p.definition.path))
}

pub(super) fn ruling_id(key: &str, number: u64, share: Share) -> String {
    format!("{key}:rule:{number}:{share:?}")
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
    let p = &run.rows()[index];
    let key = p.key.as_str();
    let name = p.shown_name();
    let mut menu = kit::LayerMenu::new(id.clone());
    let sheet = player_sheet(p);
    let named = sheet.is_some();
    if let Some(sheet) = sheet {
        // Wrap the file before it pushes this menu away from the right-click.
        let sheet = kit::secondary_text(sheet).max_w(theme::READER_MEASURE / 2.);
        menu = menu.top(sheet.px(theme::S).py(theme::XS));
    }
    let asked = run.asking().is_some_and(|asking| asking.row == index);
    for (heading, items) in run.row_menu(index) {
        for (at, (words, choice)) in items.into_iter().enumerate() {
            use RowChoice as C;
            let id = match &choice {
                C::Correct(number) => format!("{key}:correct:{}", number.id()),
                C::Rule(number, share) => ruling_id(key, number.id(), *share),
                _ => format!("{key}:{heading}:{at}:{words}"),
            };
            let mut item = match choice {
                C::Unapplied(false) | C::Rule(_, Share::Zero) => {
                    let action = match choice {
                        C::Rule(..) => format!("{heading} · {words}"),
                        _ => words.clone(),
                    };
                    kit::MenuItem::keyed(id, format!("{words}…"))
                        .accessible_name(format!("{action} after confirmation"))
                        .destructive()
                        .detail(format!("For {name}"))
                }
                C::Counter(..) | C::Save(_) | C::ConcSave(_) | C::Hit(_) | C::Rule(..) => {
                    let full = format!("{heading} · {words}");
                    kit::MenuItem::keyed(id, words).accessible_name(full)
                }
                _ => kit::MenuItem::keyed(id, words),
            };
            if at == 0 {
                item = item.heading_before(heading.clone());
            }
            let press = move |run: &mut Run, row| run.row_choice(row, choice.clone());
            menu = menu.item(item.on_click(on_row(cx, p, in_row(press))));
        }
    }
    if asked {
        return Some(menu.on_row().into_any_element());
    }
    let (turns, hint, _) = run.turns_action(index);
    let mark = if p.concentrates() {
        "Clear concentration"
    } else {
        "Mark concentration"
    };
    let on_row = |act: fn(&mut Run, usize)| on_row(cx, p, in_row(act));
    let conditions = kit::MenuItem::new("Conditions");
    let conditions = if named {
        conditions
    } else {
        conditions.heading_before(name)
    };
    menu = menu
        .item(conditions.on_click(on_row(Run::conditions_for)))
        .item(kit::MenuItem::new("Edit").on_click(on_row(|run, index| {
            run.inspect_record(index, RowFocus::CorrectTotal);
        })))
        .item(
            kit::MenuItem::new("Short note").on_click(on_row(|run, index| {
                run.inspect_record(index, RowFocus::Tag);
            })),
        )
        .item(kit::MenuItem::new("Note").on_click(on_row(|run, index| {
            run.inspect_record(index, RowFocus::Note);
        })))
        .item(kit::MenuItem::new(mark).on_click(on_row(Run::toggle_concentration)))
        .item(
            kit::MenuItem::new(turns)
                .detail(hint)
                .on_click(on_row(Run::toggle_turns)),
        );
    for condition in &p.conditions {
        let name = condition.name();
        let Some(rule) = condition_rule(run, name) else {
            continue;
        };
        let item = kit::MenuItem::new(format!("Read {name}"));
        let read = super::on_row(cx, p, move |root, _, window, cx| {
            let _ = root.app.open_entry_file(&rule);
            if let Some(handle) = crate::gui::pages::lookup::shown_focus(root) {
                window.focus(&handle, cx);
            }
        });
        menu = menu.item(item.on_click(read));
    }
    if let Some((label, press)) = run
        .row_sync_word(index)
        .and_then(|state| sync_review(state, p))
    {
        menu = menu.item(kit::MenuItem::new(label).on_click(super::on_row(cx, p, press)));
    }
    menu = menu.item(remove_item().on_click(on_row(Run::remove_by_menu)));
    Some(menu.on_row().into_any_element())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{index, index_in, on_run, play};
    use super::super::tests_open::open_saved;
    use super::*;
    use crate::fixtures::{RUN_20, Seed};
    use crate::gui::harness::Shell;

    /// The widest numbers and the most states of one row, in lists of some widths.
    #[test]
    fn a_row_counts_each_state_that_does_not_show() {
        let mut shell = Shell::small("run-roster-counts", Seed::LargeRosters);
        open_saved(&mut shell, RUN_20);
        shell.update(|root, window, _| {
            let run = root.app.encounters.run().unwrap();
            let p = &run.rows()[0];
            let scale = Plan::new(run, &[0], 560.0, 540.0, window).scale;
            let names = ["Blinded", "Incapacitated"];
            let conditions = || names.map(|name| condition_parts(p, &Condition::read(name), false));
            let [first, second] = conditions();
            let full = |part: &Part| part.width(scale, window);
            let short = |part: &Part, words| part.width_as(words, scale, window);
            let room = full(&first[0]) + short(&second[0], "Incap.") - dot(scale, window);
            let both = full(&first[0]) + full(&second[0]) - dot(scale, window);
            assert!(room < both);
            for extra in 0..=(f32::from(both - room) as usize) {
                let width = room + px(extra as f32);
                let states = States {
                    conditions: conditions().into(),
                    ..States::default()
                };
                let (parts, ..) = states.fitted(p, width, scale, window);
                let last = if width < both {
                    "Incap."
                } else {
                    "Incapacitated"
                };
                let words = Vec::from_iter(parts.iter().map(|part| part.words.as_str()));
                assert_eq!(words, ["Blinded", last], "{width:?}");
                for (part, name) in parts.iter().zip(names) {
                    assert_eq!(part.press.as_ref().unwrap().0, format!("Rule: {name}"));
                }
            }
        });
        // A hero can have the open save of an attack too.
        for (name, attacked) in [("Cinder Wolf 1", false), ("Sable Harrowgate", true)] {
            let row = index(&mut shell, name);
            on_run(&mut shell, |run| {
                run.fixture_state().participants[row].mark_concentration(true);
            });
            // The save is open, and the row shows no change.
            play(&mut shell, Command::Damage(row, 1));
            play(&mut shell, Command::Note(row + 1, format!("After {name}")));
            if attacked {
                on_run(&mut shell, |run| {
                    run.select(index_in(run, "Ember Cultist 1"));
                    run.arm_by_number(2);
                    run.row_click(row, None);
                    assert!(run.save_open(row));
                });
            }
            // One update, because each one draws the page.
            let (hidden, wrong) = shell.update(|root, window, _| {
                counts(
                    root.app.encounters.run_mut().unwrap(),
                    row,
                    attacked,
                    window,
                )
            });
            assert!(hidden > 500, "{hidden} rows of {name} hide a state");
            let count = wrong.len();
            assert!(
                wrong.is_empty(),
                "{name}, {count} wrong:\n{}",
                wrong.join("\n")
            );
        }
    }

    /// How many rows hide a state, and those that do not say so.
    fn counts(run: &mut Run, row: usize, attacked: bool, window: &Window) -> (usize, Vec<String>) {
        let names = ["Prone", "Blinded", "Poisoned", "Restrained"];
        let saved = run.rows()[row].clone();
        // A list without the column for passive Perception, and one with it.
        let others = run.state().listed().into_iter().filter(|at| *at != row);
        let others = others.partition(|at| perception(&run.rows()[*at]).is_none());
        let (unknown, known): (Vec<_>, Vec<_>) = others;
        let orders = [unknown, known].map(|rows| {
            let rows = rows.into_iter().take(5).chain([row]);
            Vec::from_iter(rows)
        });
        let plans = |run: &Run| {
            let plans = orders.iter().flat_map(|order| {
                let widths = [430.0, 441.0, 500.0, 560.0, 620.0, 900.0].into_iter();
                widths.map(|width| (width, Plan::new(run, order, width, 540.0, window)))
            });
            Vec::from_iter(plans)
        };
        let (mut hidden, mut wrong) = (0, Vec::new());
        for step in 0..3 * 3 * 2 * 2 * 2 * 6 {
            let mut at = step;
            let mut pick = |count: usize| {
                let picked = at % count;
                at /= count;
                picked
            };
            let hp = [22, 128, 1000][pick(3)];
            let temp = [0, 12, 120][pick(3)];
            let (save, total, note) = (pick(2) == 0, pick(2) == 0, pick(2) == 0);
            let conditions = [0, 1, 2, 4, 8, 13][pick(6)];
            let p = &mut run.fixture_state().participants[row];
            *p = saved.clone();
            p.set_health(Some(hp - 1), Some(hp)).unwrap();
            p.temporary_hp = temp;
            p.initiative = p.initiative.filter(|_| total);
            p.notes = if note { "Holds the bridge" } else { "" }.into();
            if !save {
                p.mark_concentration(false);
            }
            let given = (0..conditions).map(|at| match names.get(at) {
                Some(name) => Condition::read(name),
                None => Condition::read(&format!("Mark {at}")),
            });
            p.conditions = given.collect();
            let before = plans(run);
            for (width, plan) in &before {
                let (_, room) = plan.room(run, row, window);
                let states = States::new(run, row);
                let first = states.first.iter().filter(|part| !part.said).count();
                let want = first + conditions;
                let (parts, ..) = states.fitted(&run.rows()[row], px(room), plan.scale, window);
                let words = Vec::from_iter(parts.iter().map(|part| part.words.as_str()));
                let count = words.iter().find_map(|words| {
                    let count = words.strip_prefix('+').or(words.strip_suffix(" more"));
                    count?.parse::<usize>().ok()
                });
                let waits = |words: &&str| {
                    let waits = ["DC ", "Save DC ", "No initiative", "Failed", "Saved"];
                    waits.iter().any(|start| words.starts_with(start))
                };
                let is_state = |words: &&&str| {
                    waits(words)
                        || words.starts_with("Mark ")
                        || names.contains(words)
                        || ["Blind", "Pois.", "Rstr."].contains(words)
                };
                let shown = words.iter().filter(is_state).count();
                hidden += usize::from(shown < want);
                // An answer can stand in one group with the word before it.
                let told = match attacked {
                    true => shown == want || count.is_some(),
                    false => shown + count.unwrap_or(0) == want,
                };
                // What waits stands beside the count, until the names have no more room to give.
                let waiting = words.iter().filter(|words| waits(words)).count();
                if !told || (plan.name > 72.0 && !attacked && waiting < first) {
                    let (pp, name) = (plan.perception, plan.name);
                    wrong.push(format!(
                        "{width} px, PP {pp}, {hp} HP, +{temp}, {want} states: {words:?} in {room}, name {name}"
                    ));
                }
            }
            // The change that a hit shows moves no name.
            if temp == 0 {
                run.run_command(Command::Damage(row, 1));
                assert!(run.hp_change(row).is_some());
                for ((width, was), (_, now)) in before.iter().zip(plans(run)) {
                    if was.name != now.name {
                        wrong.push(format!("{width} px, {hp} HP: a hit moves the names"));
                    }
                }
                run.run_command(Command::Note(row + 1, format!("After {step}")));
            }
        }
        (hidden, wrong)
    }
}
