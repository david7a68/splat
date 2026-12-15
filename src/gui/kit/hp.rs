//! HP at a glance (`design::hp_readout`, `hp_bar`, `hp_word`): `26/33` with the current HP in its
//! state's colour and the maximum muted, a thin bar with temporary HP as a segment above it, and
//! the state's word (Bloodied, 0 HP) so colour is never the only sign.
use crate::design::{HpState, hp_state};
use crate::gui::icons;
use crate::gui::kit::{flex_row, h_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, TypeExt, XS, colors};
use gpui::{Div, Hsla, ParentElement, Pixels, SharedString, Styled, div, px, relative};

/// Give weight to missing HP. A full bar and an unknown maximum need no emphasis.
pub fn emphasize(state: HpState) -> bool {
    matches!(state, HpState::Damaged | HpState::Bloodied | HpState::Zero)
}

/// Use the same face for measuring and drawing HP in the party list, sheet and bar.
pub fn current_type(hp: Option<i64>, max: Option<i64>) -> Type {
    if emphasize(hp_state(hp, max)) {
        Type::Strong
    } else {
        Type::Numeral
    }
}

/// The colour of HP in a state (`design::hp_color`).
pub fn hp_color(state: HpState) -> Hsla {
    colors().hp.for_state(state)
}

/// The current HP's colour in a readout (healthy HP is plain text).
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

/// `26/33`: emphasize lost HP and mute the maximum. The maximum keeps a slot three digits wide,
/// so the slash holds its place from row to row.
pub fn readout(hp: Option<i64>, max: Option<i64>, max_role: Type) -> Div {
    let max_text = max.map_or_else(|| "?".to_owned(), |max| max.to_string());
    let slot = max_role.size_px() * 0.62 * (3.max(max_text.len()) as f32 + 1.0);
    readout_in_slot(hp, max, max_role, slot)
}

/// [`readout`] with the maximum's slot as the caller measured it, for a line fitted by measured
/// widths (the party bar), where the estimate would leave room unused.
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

/// A thin HP bar `width` wide, with temporary HP as a segment above its start.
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

/// The state's icon, word and colour, when it needs a word (`design::hp_word`).
pub fn word(hp: Option<i64>, max: Option<i64>) -> Option<(&'static str, &'static str, Hsla)> {
    let c = colors();
    match hp_state(hp, max) {
        HpState::Zero => Some((icons::ZERO_HP, "0 HP", c.hp.zero)),
        HpState::Bloodied => Some((icons::BLOODIED, "Bloodied", c.hp.bloodied)),
        HpState::Unknown => Some((icons::WARN, "HP unknown", c.muted)),
        _ => None,
    }
}

/// Temporary HP beside a readout: the shield and its number.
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
