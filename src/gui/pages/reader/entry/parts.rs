//! The Reader's typographic parts: a title and its subtitle, the heavy
//! rule that opens and closes a stat block, an identity line, labelled detail rows, a table of
//! facts, a section heading with its hairline, and a block of rules prose with its run-in titles.
//!
//! A column of entry parts leaves `LINE_GAP` after every item: each part ends with that gap
//! itself, so a column of them keeps one pitch with no gap of its own.
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::theme::{LINE_GAP, S, Type, TypeExt, XL, XS, colors};
use gpui::{
    AnyElement, Div, ElementId, IntoElement, ParentElement, Pixels, SharedString, Styled, Window,
    div, px,
};

/// A detail row's label column.
pub const LABEL_WIDTH: Pixels = px(112.0);

/// About 70 characters of a fact's value, in stat type.
pub const DETAIL_MEASURE: Pixels = px(330.0);

/// The least width a detail row's value keeps beside its label, about 30 characters in stat
/// type: in a narrower column (an entry in a narrow DM screen tile) the label stands above its
/// value, as Armor Class, Hit Points and Initiative do.
pub const VALUE_LEAST: Pixels = px(160.0);

/// An item of a column: `content`, then the gap after an item (`LINE_GAP`).
pub fn item(content: impl IntoElement) -> Div {
    kit::v_flex().pb(LINE_GAP).child(content)
}

/// An entry's name, in `Display`.
pub fn title(text: impl Into<SharedString>) -> Div {
    item(kit::text(Type::Display, colors().text, text))
}

/// The line under an entry's name, in muted `Small`.
pub fn subtitle(text: impl Into<SharedString>) -> Div {
    item(kit::secondary_text(text))
}

/// A heavy rule that opens and closes a stat block.
pub fn heavy_rule() -> Div {
    item(div().w_full().h(px(2.0)).flex_none().bg(colors().rule))
}

/// A hairline across the column.
pub fn rule() -> Div {
    item(kit::rule())
}

/// An italic muted identity line (`Huge · Dragon (Chromatic) · Chaotic Evil`), then `S`.
pub fn identity(text: impl Into<SharedString>) -> Div {
    item(kit::text(Type::ProseItalic, colors().muted, text)).pb(LINE_GAP + S)
}

/// A reader's section heading (`kit::ruled_heading`).
pub fn section_heading(title: impl Into<SharedString>, first: bool) -> Div {
    kit::ruled_heading(title, first)
}

/// Muted `Small` help words at most the reader's measure wide.
pub fn help(text: impl Into<SharedString>) -> Div {
    item(kit::secondary_text(text))
}

/// One detail row: a `StatLabel` label in its own column, then `value` wrapped at the detail
/// measure. A label too long for its column takes its own line; a label is never cut. In a
/// column with less than `VALUE_LEAST` for the value beside the label, the value goes under its
/// label (the row wraps: the layout decides, so no caller passes a width). `line` is the value's
/// line height, which the label shares so the two stand on one baseline.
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

/// One row of a reference table: a label column, then a wrapped `Stat` value.
pub fn detail(label: &str, value: impl Into<SharedString>, window: &Window) -> Div {
    stat_detail(label, value, colors().text, window)
}

/// One detail row of a stat block (Speed, Senses, …): every line has the link pitch (`XL`), as
/// the lines of a row with dice links do.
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
        // Wrap between senses first, keeping each name with its distance or score.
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

/// A tight table of facts, then `S`. Rulebooks use rows for this, not tiles.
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

/// Imported rules text: each paragraph's run-in title (`Bite.`) in bold, in the reader's prose.
pub fn source_prose(
    id: impl Into<ElementId>,
    text: &str,
    document: Option<crate::lookup::NoteFile>,
) -> AnyElement {
    kit::Markdown::new(id, super::prose_text(text))
        .document(document)
        .into_any_element()
}

/// The child id `name` under `id`.
pub fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into())
}
