use crate::design::{HpState, hp_state};
use crate::gui::icons;
use crate::gui::kit::{flex_row, h_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, TypeExt, XS, colors};
use gpui::{Div, Hsla, ParentElement, Pixels, SharedString, Styled, div, px, relative};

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

pub fn readout(hp: Option<i64>, max: Option<i64>, max_role: Type) -> Div {
    let max_text = max.map_or_else(|| "?".to_owned(), |max| max.to_string());
    let slot = max_role.size_px() * 0.62 * (3.max(max_text.len()) as f32 + 1.0);
    readout_in_slot(hp, max, max_role, slot)
}

pub fn readout_in_slot(hp: Option<i64>, max: Option<i64>, max_role: Type, slot: Pixels) -> Div {
    let c = colors();
    let state = hp_state(hp, max);
    let max_text = max.map_or_else(|| "?".to_owned(), |max| max.to_string());
    flex_row()
        .items_baseline()
        .flex_none()
        .child(
            div()
                .ty(current_type(hp, max))
                .text_color(current_color(state))
                .child(hp.map_or_else(|| "?".to_owned(), |hp| hp.to_string())),
        )
        .child(
            div()
                .ty(max_role)
                .text_color(c.muted)
                .min_w(slot)
                .child(crate::design::fraction("", &max_text)),
        )
}

pub fn bar(hp: Option<i64>, max: Option<i64>, temp: i64, width: Pixels) -> Div {
    let c = colors();
    let mut track = div()
        .relative()
        .w(width)
        .h(px(3.0))
        .rounded(px(1.0))
        .bg(c.hp.track);
    if let (Some(hp), Some(max)) = (hp, max)
        && max > 0
    {
        let fraction = (hp as f32 / max as f32).clamp(0.0, 1.0);
        track = track.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(relative(fraction))
                .rounded(px(1.0))
                .bg(hp_color(hp_state(Some(hp), Some(max)))),
        );
        if temp > 0 {
            let part = (temp as f32 / max as f32).clamp(0.0, 1.0);
            track = track.child(
                div()
                    .absolute()
                    .top(px(-2.0))
                    .left_0()
                    .h(px(2.0))
                    .min_w(px(3.0))
                    .w(relative(part))
                    .bg(c.hp.temp),
            );
        }
    }
    track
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

pub fn temp(temp: i64, role: Type) -> Div {
    let c = colors();
    h_flex()
        .gap(XS)
        .flex_none()
        .child(
            div()
                .icon_font(role)
                .text_color(c.hp.temp)
                .child(SharedString::new_static(icons::TEMP_HP)),
        )
        .child(
            div()
                .ty(role)
                .text_color(c.hp.temp)
                .child(format!("+{temp}")),
        )
}
