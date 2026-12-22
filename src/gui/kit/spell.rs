use super::{Markdown, fact, text, v_flex, wrapping_row};
use crate::gui::theme::{S, Type, XS, colors};
use crate::library::reader::SpellDisplay;
use gpui::{AnyElement, Div, ElementId, ParentElement, Styled};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Read,
    PreviewRoll,
    Target,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "Press the name to read the spell.",
            Self::PreviewRoll => "Press to preview this roll.",
            Self::Target => "Press to choose a target.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub action: Action,
    pub roll: Option<String>,
    pub hint: String,
}

impl Preview {
    pub fn read(roll: Option<String>) -> Self {
        Self {
            action: Action::Read,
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

pub enum Mode<'a> {
    Reference,
    Preview(Option<&'a Preview>),
    Combat(Option<AnyElement>),
}

pub fn compact(id: impl Into<ElementId>, spell: &SpellDisplay, mode: Mode<'_>) -> Div {
    let c = colors();
    let mut body = v_flex().w_full().gap(S);
    let description = Markdown::new(id, spell.description.clone()).in_card();
    let mut casting = v_flex().w_full().gap(XS);
    let combat = matches!(mode, Mode::Combat(_));
    match mode {
        Mode::Reference => {
            if !spell.facts.is_empty() {
                body = body.child(facts(spell, |_| None));
            }
            return body.child(description);
        }
        Mode::Preview(Some(preview)) => {
            if let Some(roll) = &preview.roll {
                casting = casting.child(text(Type::Strong, c.text, roll.clone()));
            }
            if !preview.hint.is_empty() {
                casting = casting.child(super::secondary_text(preview.hint.clone()));
            }
        }
        Mode::Preview(None) => {}
        Mode::Combat(controls) => casting = casting.children(controls),
    }
    let secondary = |(label, _): &&(String, String)| {
        matches!(label.as_str(), "School" | "Classes") || (!combat && label == "Components")
    };
    let mut reference = None;
    for (extra, color) in [(false, c.text), (true, c.muted)] {
        let mut group = spell
            .facts
            .iter()
            .filter(|fact| secondary(fact) == extra)
            .peekable();
        if group.peek().is_some() {
            let facts = row(group, color, |_| None);
            if combat && extra {
                reference = Some(facts);
            } else {
                casting = casting.child(facts);
            }
        }
    }
    if let Some(level) = spell.printed_level {
        casting = casting.child(text(
            Type::Group,
            c.text,
            format!("Printed rules · Level {level}"),
        ));
    }
    body.child(casting).child(description).children(reference)
}
