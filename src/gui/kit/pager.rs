use super::{Button, IconButton, button, h_flex, secondary_text, wrapping_row};
use crate::gui::{
    icons,
    theme::{Density, L, S},
};
use gpui::{App, Div, ElementId, ParentElement, SharedString, Styled, Window};

pub struct Pager<K> {
    section: ElementId,
    previous: Option<K>,
    next: Option<K>,
    count: Option<SharedString>,
    density: Density,
}

impl<K: 'static> Pager<K> {
    pub fn new(section: impl Into<ElementId>, previous: Option<K>, next: Option<K>) -> Self {
        Self {
            section: section.into(),
            previous,
            next,
            count: None,
            density: Density::Scan,
        }
    }

    properties! {
        count(text),
        density(Density),
    }

    fn turns(
        &mut self,
        turn: impl Fn(&K, &mut Window, &mut App) + 'static,
        button: impl Fn(ElementId, &'static str, &'static str) -> Button,
    ) -> [Button; 2] {
        let turn = std::rc::Rc::new(turn);
        let slot = |key: &'static str, label, icon, to: Option<K>, end: &'static str| {
            let turn = turn.clone();
            button((self.section.clone(), key).into(), label, icon)
                .blocked(to.is_none().then_some(end))
                .on_click(move |_, window, cx| {
                    if let Some(to) = &to {
                        turn(to, window, cx);
                    }
                })
        };
        let (back, next) = (self.previous.take(), self.next.take());
        let (first, last) = ("This is the first page.", "This is the last page.");
        [
            slot("previous", "Previous", icons::PREVIOUS, back, first),
            slot("next", "Next", icons::NEXT, next, last),
        ]
    }

    pub fn on_turn(mut self, turn: impl Fn(&K, &mut Window, &mut App) + 'static) -> Div {
        let density = self.density;
        let turns = self.turns(turn, |id, label, _| {
            Button::quiet(id, label).density(density)
        });
        self.line(button::line(turns))
    }

    pub fn icons(mut self, name: &str, turn: impl Fn(&K, &mut Window, &mut App) + 'static) -> Div {
        let turns = self.turns(turn, |id, label, icon| {
            IconButton::new(id, icon, format!("{label} {name}"))
        });
        self.line(h_flex().gap(S).children(turns))
    }

    fn line(self, turns: Div) -> Div {
        wrapping_row()
            .gap_x(L)
            .child(turns.flex_none())
            .children(self.count.map(secondary_text))
    }
}
