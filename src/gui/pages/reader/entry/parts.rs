//! The Reader's typographic parts: rules, an identity line and labelled detail rows.
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::theme::{LINE_GAP, S, Type, TypeExt, XL, XS, colors};
use gpui::{
    Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div, px,
};

const LABEL_WIDTH: Pixels = px(112.0);
const DETAIL_MEASURE: Pixels = px(330.0);
pub const VALUE_LEAST: Pixels = px(160.0);

pub fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into())
}

pub fn item(content: impl IntoElement) -> Div {
    kit::v_flex().pb(LINE_GAP).child(content)
}

pub fn heavy_rule() -> Div {
    item(div().w_full().h(px(2.0)).flex_none().bg(colors().rule))
}

pub fn rule() -> Div {
    item(kit::rule())
}

pub fn identity(text: impl Into<SharedString>) -> Div {
    item(kit::text(Type::ProseItalic, colors().muted, text)).pb(LINE_GAP + S)
}

pub fn help(text: impl Into<SharedString>) -> Div {
    item(kit::secondary_text(text))
}

pub(super) fn words(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let shown = div().child(kit::markdown::select::label(text.clone()));
    #[cfg(test)]
    let shown = kit::shown_text(shown, &text);
    shown
}

pub fn detail_row(label: &str, line: Pixels, value: impl IntoElement, window: &Window) -> Div {
    let label = human_label(label);
    let wide = kit::measure::exact_width(window, Type::StatLabel, &label) > LABEL_WIDTH - XS;
    let label = words(label)
        .ty(Type::StatLabel)
        .line_height(line)
        .text_color(colors().text);
    if wide {
        return kit::v_flex()
            .pb(px(2.0))
            .child(item(label))
            .child(div().max_w(DETAIL_MEASURE).child(value));
    }
    let value = div()
        .flex_grow(1.0)
        .flex_shrink(1.0)
        .flex_basis(VALUE_LEAST)
        .min_w_0()
        .max_w(DETAIL_MEASURE)
        .child(value);
    kit::flex_row()
        .flex_wrap()
        .gap_x(S)
        .pb(px(2.0))
        .child(div().w(LABEL_WIDTH).flex_none().child(label))
        .child(value)
}

pub fn detail(label: &str, value: impl Into<SharedString>, window: &Window) -> Div {
    stat_detail(label, value, colors().text, window)
}

pub fn stat_detail(
    label: &str,
    value: impl Into<SharedString>,
    color: gpui::Hsla,
    window: &Window,
) -> Div {
    let value = value.into();
    let part = |text: SharedString| {
        let shown = words(text).ty(Type::Stat).line_height(XL);
        shown.text_color(color).max_w_full()
    };
    let shown = if label == "Senses" {
        let senses = value.split_inclusive([',', ';']);
        kit::wrapping_row()
            .gap_x(XS)
            .children(senses.map(|sense| part(sense.trim().to_owned().into())))
    } else {
        part(value)
    };
    detail_row(label, XL, shown, window)
}

pub(super) fn fact(out: &mut super::Out<'_>, label: &str, value: impl Into<SharedString>) -> Div {
    let value = value.into();
    let mark = out.fact_mark(|| format!("{label} {value}"));
    let color = match label {
        "Classes" => colors().muted,
        _ => colors().text,
    };
    let row = stat_detail(label, value, color, out.window);
    row.relative().children(mark)
}
