use super::{Markdown, fact, text, v_flex, wrapping_row};
use crate::gui::theme::{S, Type, XS, colors};
use crate::library::reader::SpellDisplay;
use gpui::{AnyElement, Div, ElementId, ParentElement, Styled};

pub const ROLL: &str = "Press to roll this.";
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

fn row<'a>(facts: impl Iterator<Item = &'a (String, String)>, color: gpui::Hsla) -> Div {
    let words = |(label, value): &(String, String)| {
        let words = fact::words(label, [value.as_str()]);
        text(Type::Small, color, words).max_w_full()
    };
    wrapping_row().gap_x(S).children(facts.map(words))
}

/// The facts in one run, for a preview.
pub fn facts(spell: &SpellDisplay) -> Div {
    row(spell.facts.iter(), colors().text)
}

/// A spell's rules under `above`. In a fight, what does not change the casting comes last, and
/// `fight` puts its links in the rules.
pub fn compact(
    id: impl Into<ElementId>,
    spell: &SpellDisplay,
    above: Option<AnyElement>,
    fight: Option<&dyn Fn(Markdown) -> Markdown>,
) -> Div {
    let c = colors();
    let secondary = |(label, _): &&(String, String)| {
        label == "Classes" || (fight.is_some() && label == "School")
    };
    let group = |extra, color| {
        let mut group = spell.facts.iter().filter(|fact| secondary(fact) == extra);
        let first = group.next()?;
        Some(row(std::iter::once(first).chain(group), color))
    };
    let (mut other, mut last) = (group(true, c.muted), None);
    if fight.is_some() {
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
    let rules = Markdown::new(id, spell.description.clone()).in_card();
    v_flex()
        .w_full()
        .gap(S)
        .child(casting)
        .child(match fight {
            Some(linked) => linked(rules),
            None => rules.ends_flush(),
        })
        .children(last)
}
