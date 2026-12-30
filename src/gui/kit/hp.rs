use crate::design::{HpState, hp_state, or_unknown as known};
use crate::gui::kit::flex_row;
use crate::gui::kit::motion::{self, Length};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{PARTY_SMALL, RunScale, S, Type, TypeExt, colors};
use gpui::{App, Div, Hsla, ParentElement, Pixels, Styled, Window, div, prelude::*, px, relative};

pub fn emphasize(state: HpState) -> bool {
    matches!(state, HpState::Damaged | HpState::Bloodied | HpState::Zero)
}

pub fn current_type(hp: Option<i64>, max: Option<i64>) -> Type {
    if emphasize(hp_state(hp, max)) {
        Type::Strong
    } else {
        Type::Numeral
    }
}

pub fn hp_color(state: HpState) -> Hsla {
    colors().hp.for_state(state)
}

pub fn current_color(state: HpState) -> Hsla {
    let c = colors();
    match state {
        HpState::Unknown => c.muted,
        HpState::Healthy => c.text,
        _ => c.hp.for_state(state),
    }
}

pub const BAR_GAP: Pixels = px(2.0);
pub const BAR_HEIGHT: Pixels = px(3.0);

pub fn readout(hp: Option<i64>, max: Option<i64>) -> Readout {
    let digits = 3.max(known(max).len()) as f32 + 1.0;
    let slot = Type::Small.size_px() * 0.62 * digits;
    readout_in_slot(hp, max, slot, &PARTY_SMALL)
}

pub fn readout_in_slot(
    hp: Option<i64>,
    max: Option<i64>,
    slot: Pixels,
    scale: &RunScale,
) -> Readout {
    Readout {
        hp,
        max,
        slot,
        temp: None,
        scale: *scale,
    }
}

/// The current HP, the maximum and the temporary HP, on one baseline.
#[derive(IntoElement)]
pub struct Readout {
    hp: Option<i64>,
    max: Option<i64>,
    slot: Pixels,
    temp: Option<(i64, bool)>,
    scale: RunScale,
}

impl Readout {
    /// Width of the same three pieces that render on the current HP's baseline.
    pub fn width(&self, window: &Window) -> Pixels {
        let width = |ty: Type, size, words: &str| {
            super::measure::shaped(window, ty.font(), px(size), words).ceil()
        };
        let current = current_type(self.hp, self.max);
        let hp = width(current, self.scale.hp, &known(self.hp));
        let max = crate::design::fraction("", known(self.max));
        let max = width(Type::Small, self.scale.hp_max, &max);
        let temp = self.temp.map(|(value, whole)| {
            S + super::measure::width(window, Type::Small, &temp_words(value, whole))
        });
        hp + max.max(self.slot) + temp.unwrap_or_default()
    }

    /// The temporary HP after the maximum, `whole` with its word.
    pub fn temp(self, temp: i64, whole: bool) -> Self {
        let temp = (temp > 0).then_some((temp, whole));
        Self { temp, ..self }
    }
}

/// `words` of this type and size stand on the baseline of the current HP, in a line of its height.
pub fn beside(
    window: &Window,
    (on, line): ((Type, f32), Pixels),
    part: (Type, f32),
    words: Div,
) -> Div {
    let down = super::measure::onto_baseline(window, line, on, part);
    let words = words.text_size(px(part.1)).line_height(line);
    // The part moves its words, so its own box stays in the line.
    div().child(words.relative().top(down))
}

/// The type and the line of the current HP.
fn current_line(hp: Option<i64>, max: Option<i64>, scale: &RunScale) -> ((Type, f32), Pixels) {
    let now = current_type(hp, max);
    ((now, scale.hp), now.line_px() * (scale.hp / now.size()))
}

/// The temporary HP as a part of its own beside a readout with its bar under it.
pub fn temp_beside(
    window: &Window,
    (hp, max): (Option<i64>, Option<i64>),
    scale: &RunScale,
    words: Div,
) -> Div {
    let on = current_line(hp, max, scale);
    beside(window, on, (Type::Small, scale.condition), words).mb(BAR_GAP + BAR_HEIGHT)
}

impl RenderOnce for Readout {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (hp, max, scale) = (self.hp, self.max, self.scale);
        let (color, on) = (
            current_color(hp_state(hp, max)),
            current_line(hp, max, &scale),
        );
        let ((now, size), _) = on;
        let max = super::secondary_text(crate::design::fraction("", known(max)));
        let max = beside(window, on, (Type::Small, scale.hp_max), max);
        let extra = self.temp.map(|(now, whole)| {
            let small = (Type::Small, Type::Small.size());
            beside(window, on, small, temp(now, whole)).ml(S)
        });
        flex_row()
            .flex_none()
            .child(super::text(now, color, known(hp)).ty_at(now, size))
            .child(max.min_w(self.slot))
            .children(extra)
    }
}

fn share(amount: i64, max: Option<i64>) -> f32 {
    max.map_or(0., |max| (amount as f32 / max as f32).clamp(0.0, 1.0))
}

/// HP on its way to a new number.
#[derive(Clone, Copy)]
pub struct Moving {
    /// After a loss, how far the lost part still reaches. After a gain, how far the bar has grown.
    drawn: f32,
    /// Below 0 after a loss, above 0 after a gain.
    tint: f32,
}

/// The number and its state change at once. Only the bar and the tints take time. A second hit
/// adds to the lost part that still shows.
pub fn moving(
    id: &str,
    hp: Option<i64>,
    max: Option<i64>,
    window: &mut Window,
    cx: &mut App,
) -> Moving {
    let id = |part| gpui::ElementId::Name(format!("{id}-{part}").into());
    let sign = |was: &Option<i64>| if *was > hp { -1.0 } else { 1.0 };
    let tint = motion::tint(id("tint"), &hp, sign, window, cx);
    let place = |hp: Option<i64>, max: Option<i64>| {
        let max = max.filter(|max| *max > 0);
        share(hp.unwrap_or(0), max)
    };
    let length = if tint < 0.0 {
        Length::Loss
    } else {
        Length::Move
    };
    // A gain grows from the end of the bar, not from the end of a lost part.
    let from = |(was, max): &(Option<i64>, _), drawn: f32| match *was > hp {
        true => drawn,
        false => drawn.min(place(*was, *max)),
    };
    let to = place(hp, max);
    let drawn = motion::follow(id("bar"), &(hp, max), to, length, from, window, cx);
    Moving { drawn, tint }
}

/// Behind the whole reading, in a relative parent with lines of `size`. It has 2 px round the
/// digits at each size, and ends above the bar.
pub fn changed_tint(moving: Moving, size: f32) -> Option<Div> {
    let c = colors().result;
    let color = if moving.tint < 0.0 {
        c.error
    } else {
        c.success
    };
    (moving.tint != 0.0).then(|| {
        div()
            .absolute()
            .top(px(size * 0.18 - 2.0))
            .bottom(px(size * 0.125 - 2.0))
            .left(px(-1.0))
            .right(px(-1.0))
            .rounded(crate::gui::theme::RADIUS_CONTROL)
            .bg(color.opacity(0.2 * moving.tint.abs()))
    })
}

pub fn bar(hp: Option<i64>, max: Option<i64>, temp: i64, width: Pixels) -> Div {
    bar_moving(hp, max, temp, width, None)
}

pub fn bar_moving(
    hp: Option<i64>,
    max: Option<i64>,
    temp: i64,
    width: Pixels,
    moving: Option<Moving>,
) -> Div {
    let c = colors();
    let part = |share: f32, color: Hsla| div().absolute().left_0().w(relative(share)).bg(color);
    let known = max.is_some_and(|max| max > 0);
    let rest = Moving {
        drawn: share(hp.unwrap_or(0), max.filter(|_| known)),
        tint: 0.0,
    };
    let Moving { drawn, tint } = moving.unwrap_or(rest);
    let filled = hp.filter(|_| known).map(|now| {
        let gain = c.result.success.opacity(tint.max(0.0));
        let color = hp_color(hp_state(hp, max)).blend(gain);
        part(drawn.min(share(now, max)), color)
    });
    let lost = (tint < 0.0 && drawn > rest.drawn).then(|| part(drawn, c.result.error));
    let bar = |bar: Div| bar.top_0().h_full().rounded(px(1.0));
    let extra = (temp > 0 && filled.is_some()).then(|| part(share(temp, max), c.hp.temp));
    div()
        .relative()
        .w(width)
        .h(BAR_HEIGHT)
        .rounded(px(1.0))
        .bg(c.hp.track)
        .children(lost.map(bar))
        .children(filled.map(bar))
        .children(extra.map(|bar| bar.top(px(-2.0)).h(px(2.0)).min_w(px(3.0))))
}

pub fn word(hp: Option<i64>, max: Option<i64>) -> Option<(&'static str, &'static str, Hsla)> {
    let word = crate::design::hp_word(hp, max);
    word.map(|(icon, word, color)| (icon, word, crate::gui::theme::color(color)))
}

/// `+5 temp`, or `+5` where the words around it have no room.
pub fn temp_words(temp: i64, whole: bool) -> String {
    match whole {
        true => crate::design::temp_hp_text(temp),
        false => format!("+{temp}"),
    }
}

pub fn temp(temp: i64, whole: bool) -> Div {
    let words = temp_words(temp, whole);
    super::text(Type::Small, colors().hp.temp, words).flex_none()
}
