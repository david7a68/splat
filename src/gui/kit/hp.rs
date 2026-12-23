use crate::design::{HpState, hp_state};
use crate::gui::icons;
use crate::gui::kit::{flex_row, h_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{PARTY_SMALL, RunScale, Type, TypeExt, XS, colors};
use gpui::{Div, Hsla, ParentElement, Pixels, Styled, div, px, relative};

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
        HpState::Zero => c.hp.zero,
        HpState::Bloodied => c.hp.bloodied,
        HpState::Damaged => c.hp.damaged,
        HpState::Unknown => c.muted,
        HpState::Healthy => c.text,
    }
}

fn known(value: Option<i64>) -> String {
    value.map_or_else(|| "?".to_owned(), |value| value.to_string())
}

pub fn readout(hp: Option<i64>, max: Option<i64>) -> Div {
    let digits = 3.max(known(max).len()) as f32 + 1.0;
    let slot = Type::Small.size_px() * 0.62 * digits;
    readout_in_slot(hp, max, slot, &PARTY_SMALL)
}

pub fn readout_in_slot(
    hp: Option<i64>,
    max: Option<i64>,
    slot: Pixels,
    scale: &RunScale,
) -> Div {
    let color = current_color(hp_state(hp, max));
    let max_words = super::secondary_text(crate::design::fraction("", known(max)));
    let now = current_type(hp, max);
    flex_row()
        .items_baseline()
        .flex_none()
        .child(super::text(now, color, known(hp)).ty_at(now, scale.hp))
        .child(max_words.ty_at(Type::Small, scale.hp_max).min_w(slot))
}

pub fn bar(hp: Option<i64>, max: Option<i64>, temp: i64, width: Pixels) -> Div {
    let c = colors();
    let part = |amount: i64, color: Hsla| {
        let share = max.map_or(0., |max| (amount as f32 / max as f32).clamp(0.0, 1.0));
        div().absolute().left_0().w(relative(share)).bg(color)
    };
    let known = max.is_some_and(|max| max > 0);
    let filled = hp.filter(|_| known);
    let filled = filled.map(|now| part(now, hp_color(hp_state(hp, max))));
    let extra = (temp > 0 && filled.is_some()).then(|| part(temp, c.hp.temp));
    div()
        .relative()
        .w(width)
        .h(px(3.0))
        .rounded(px(1.0))
        .bg(c.hp.track)
        .children(filled.map(|bar| bar.top_0().h_full().rounded(px(1.0))))
        .children(extra.map(|bar| bar.top(px(-2.0)).h(px(2.0)).min_w(px(3.0))))
}

pub fn word(hp: Option<i64>, max: Option<i64>) -> Option<(&'static str, &'static str, Hsla)> {
    let c = colors();
    match hp_state(hp, max) {
        HpState::Zero => Some((icons::ZERO_HP, "0 HP", c.hp.zero)),
        HpState::Bloodied => Some((icons::BLOODIED, "Bloodied", c.hp.bloodied)),
        HpState::Unknown => Some((icons::WARN, "HP unknown", c.muted)),
        _ => None,
    }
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
