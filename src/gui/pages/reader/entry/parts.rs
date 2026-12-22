//! The Reader's typographic parts: a title and its subtitle, the heavy
//! rule that opens and closes a stat block, an identity line, labelled detail rows, a table of
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::theme::{LINE_GAP, S, Type, TypeExt, XL, XS, colors};
use gpui::{
    AnyElement, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled, Window,
    div, px,
};

pub const LABEL_WIDTH: Pixels = px(112.0);

pub const DETAIL_MEASURE: Pixels = px(330.0);

pub const VALUE_LEAST: Pixels = px(160.0);

pub fn item(content: impl IntoElement) -> Div {
    kit::v_flex().pb(LINE_GAP).child(content)
}

pub fn title(text: impl Into<SharedString>) -> Div {
    item(kit::text(Type::Display, colors().text, text))
}

pub fn subtitle(text: impl Into<SharedString>) -> Div {
    item(kit::secondary_text(text))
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

pub fn section_heading(title: impl Into<SharedString>, first: bool) -> Div {
    kit::ruled_heading(title, first)
}

pub fn help(text: impl Into<SharedString>) -> Div {
    item(kit::secondary_text(text))
}

pub fn detail_row(label: &str, line: Pixels, value: impl IntoElement, window: &Window) -> Div {
    let c = colors();
    let label = human_label(label);
    let words = || {
        div()
            .ty(Type::StatLabel)
            .line_height(line)
            .text_color(c.text)
            .child({
                let shown = div().child(kit::markdown::select::label(label.clone()));
                #[cfg(test)]
                let shown = kit::shown_text(shown, &label);
                shown
            })
    };
    if kit::measure::exact_width(window, Type::StatLabel, &label) > LABEL_WIDTH - XS {
        return kit::v_flex()
            .pb(px(2.0))
            .child(item(words()))
            .child(div().max_w(DETAIL_MEASURE).child(value));
    }
    kit::flex_row()
        .flex_wrap()
        .gap_x(S)
        .pb(px(2.0))
        .child(div().w(LABEL_WIDTH).flex_none().child(words()))
        .child(
            div()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(VALUE_LEAST)
                .min_w_0()
                .max_w(DETAIL_MEASURE)
                .child(value),
        )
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
    let part = |words: SharedString| {
        let shown = div()
            .ty(Type::Stat)
            .line_height(XL)
            .text_color(color)
            .child(kit::markdown::select::label(words.clone()));
        #[cfg(test)]
        let shown = kit::shown_text(shown, &words);
        shown
    };
    let shown = if label == "Senses" {
        kit::wrapping_row().gap_x(XS).children(
            value
                .split_inclusive([',', ';'])
                .map(|sense| part(sense.trim().to_owned().into()).max_w_full()),
        )
    } else {
        part(value)
    };
    detail_row(label, XL, shown, window)
}

pub(super) fn fact(out: &mut super::Out<'_>, label: &str, value: impl Into<SharedString>) -> Div {
    let value = value.into();
    let mark = out.fact_mark(|| format!("{label} {value}"));
    detail(label, value, out.window).relative().children(mark)
}

pub(super) fn facts(facts: &[(String, String)], out: &mut super::Out<'_>) -> Option<Div> {
    if facts.is_empty() {
        return None;
    }
    Some(
        kit::v_flex().pb(S).children(
            facts
                .iter()
                .map(|(label, value)| fact(out, label, value.clone())),
        ),
    )
}

pub fn source_prose(
    id: impl Into<ElementId>,
    text: &str,
    document: Option<crate::lookup::NoteFile>,
) -> AnyElement {
    kit::Markdown::new(id, super::prose_text(text))
        .document(document)
        .into_any_element()
}

pub fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into())
}
