//! A note’s Sections menu and the order used by an outline of the same words.
use super::{IconButton, MenuButton, MenuItem};
use gpui::{App, ElementId, Window};
use splat_content_ui::note_draft::headings::{Heading, HeadingKey, Headings};
use std::collections::HashMap;

pub(crate) fn button(
    id: impl Into<ElementId>,
    trigger: impl Into<ElementId>,
    words: usize,
) -> MenuButton {
    let noun = if words == 1 { "word" } else { "words" };
    let count = crate::design::components::grouped_number(words);
    let trigger = IconButton::new(trigger, crate::gui::icons::OUTLINE, "Sections");
    let trigger = trigger.hint("Sections and word count");
    MenuButton::icon(id, trigger).heading(format!("{count} {noun}"))
}

/// Build on demand. The caller validates the note and its revision on activation.
pub(crate) fn choices(
    headings: &Headings<'_>,
    jump: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Vec<MenuItem> {
    let order = HeadingOrder::new(headings);
    headings
        .iter()
        .enumerate()
        .map(|(at, heading)| {
            let jump = jump.clone();
            MenuItem::keyed(format!("heading-{at}"), order.label(at, heading))
                .on_click(move |_, window, cx| jump(at, window, cx))
        })
        .collect()
}

/// The outline and both heading menus number the same names in note order.
pub(crate) struct HeadingOrder {
    pub(crate) places: HashMap<HeadingKey, Vec<usize>>,
    pub(crate) occurrences: Vec<usize>,
}

impl HeadingOrder {
    pub(crate) fn new(headings: &Headings<'_>) -> Self {
        let mut places = HashMap::<HeadingKey, Vec<usize>>::new();
        let mut occurrences = Vec::with_capacity(headings.as_slice().len());
        for (at, heading) in headings.iter().enumerate() {
            let same = places.entry(heading.key.clone()).or_default();
            occurrences.push(same.len());
            same.push(at);
        }
        Self {
            places,
            occurrences,
        }
    }

    pub(crate) fn label(&self, at: usize, heading: &Heading) -> String {
        let count = self.places[&heading.key].len();
        let words = match heading.words.as_str() {
            "" => "Untitled section",
            words => words,
        };
        if count == 1 {
            return words.to_owned();
        }
        format!("{words} · {} of {count}", self.occurrences[at] + 1)
    }
}
