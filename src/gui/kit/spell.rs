use super::{Markdown, fact, text, v_flex, wrapping_row};
use crate::gui::theme::{S, Type, XS, colors};
use crate::library::reader::SpellDisplay;
use gpui::{AnyElement, Div, ElementId, ParentElement, Styled};

pub const PREVIEW_ROLL: &str = "Press to preview this roll.";
pub const CHOOSE_TARGET: &str = "Press to choose a target.";

/// What a spell's card says above its rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// What a press on the spell does.
    pub press: &'static str,
    pub roll: Option<String>,
    pub hint: String,
}

impl Preview {
    pub fn read(roll: Option<String>) -> Self {
        Self {
            press: "Press the name to read the spell.",
            roll,
            hint: String::new(),
        }
    }
}

fn row<'a>(
    facts: impl Iterator<Item = &'a (String, String)>,
    color: gpui::Hsla,
    mut mark: impl FnMut(&str) -> Option<AnyElement>,
) -> Div {
    wrapping_row()
        .gap_x(S)
        .children(facts.map(|(label, value)| {
            let words = fact::words(label, [value.as_str()]);
            let found = mark(&words);
            text(Type::Small, color, words)
                .max_w_full()
                .relative()
                .children(found)
        }))
}

pub fn facts(spell: &SpellDisplay, mark: impl FnMut(&str) -> Option<AnyElement>) -> Div {
    row(spell.facts.iter(), colors().text, mark)
}

pub fn parts(
    id: impl Into<ElementId>,
    spell: &SpellDisplay,
    mark: impl FnMut(&str) -> Option<AnyElement>,
) -> (Div, Markdown) {
    (
        facts(spell, mark),
        Markdown::new(id, spell.description.clone()),
    )
}

/// A spell's rules under `above`. In a fight, what does not change the casting comes last.
pub fn compact(
    id: impl Into<ElementId>,
    spell: &SpellDisplay,
    above: Option<AnyElement>,
    fight: bool,
) -> Div {
    let c = colors();
    let secondary = |(label, _): &&(String, String)| {
        matches!(label.as_str(), "School" | "Classes") || (!fight && label == "Components")
    };
    let group = |extra, color| {
        let mut group = spell.facts.iter().filter(|fact| secondary(fact) == extra);
        let first = group.next()?;
        Some(row(std::iter::once(first).chain(group), color, |_| None))
    };
    let (mut other, mut last) = (group(true, c.muted), None);
    if fight {
        std::mem::swap(&mut other, &mut last);
    }
    let level = spell.printed_level.map(|level| {
        text(
            Type::Group,
            c.text,
            format!("Printed rules · Level {level}"),
        )
    });
    let casting = v_flex()
        .w_full()
        .gap(XS)
        .children(above)
        .children(group(false, c.text))
        .children(other)
        .children(level);
    v_flex()
        .w_full()
        .gap(S)
        .child(casting)
        .child(Markdown::new(id, spell.description.clone()).in_card())
        .children(last)
}
