//! Page turns belong to the section. Their positions and keyboard handles
//! stay the same when a target changes, disappears or gains a digit.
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
    name: Option<SharedString>,
    density: Density,
}

impl<K: 'static> Pager<K> {
    pub fn new(section: impl Into<ElementId>, previous: Option<K>, next: Option<K>) -> Self {
        Self {
            section: section.into(),
            previous,
            next,
            count: None,
            name: None,
            density: Density::Scan,
        }
    }

    properties! {
        count(text),
        name(text),
        density(Density),
    }

    /// Both variants take the same pair of slots. Only the callback knows the target.
    fn slots(
        self,
        turn: impl Fn(&K, &mut Window, &mut App) + 'static,
        icon_name: Option<&str>,
    ) -> Div {
        let turn = std::rc::Rc::new(turn);
        let section = std::sync::Arc::new(self.section);
        let slots = [
            (
                "previous",
                "Previous",
                icons::PREVIOUS,
                self.previous,
                "This is the first page.",
            ),
            (
                "next",
                "Next",
                icons::NEXT,
                self.next,
                "This is the last page.",
            ),
        ]
        .map(|(key, label, icon, target, reason)| {
            let id = ElementId::NamedChild(section.clone(), key.into());
            let action = target
                .map(|target| {
                    let turn = turn.clone();
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        turn(&target, window, cx)
                    }
                })
                .ok_or(reason);
            (id, label, icon, action)
        });
        let controls = if let Some(name) = icon_name {
            h_flex()
                .gap(S)
                .children(slots.map(|(id, label, icon, action)| {
                    let button = IconButton::new(id, icon, format!("{label} {name}"));
                    match action {
                        Ok(click) => button.on_click(click),
                        Err(reason) => button.blocked(Some(reason)),
                    }
                }))
        } else {
            button::line(slots.map(|(id, label, _, action)| {
                let mut button = Button::quiet(id, label).density(self.density);
                if let Some(name) = &self.name {
                    button = button.name(format!("{label} · {name}"));
                }
                match action {
                    Ok(click) => button.on_click(click),
                    Err(reason) => button.blocked(Some(reason)),
                }
            }))
        };
        wrapping_row()
            .gap_x(L)
            .child(controls.flex_none())
            .children(self.count.map(secondary_text))
    }

    pub fn on_turn(self, turn: impl Fn(&K, &mut Window, &mut App) + 'static) -> Div {
        self.slots(turn, None)
    }

    pub fn icons(self, name: &str, turn: impl Fn(&K, &mut Window, &mut App) + 'static) -> Div {
        self.slots(turn, Some(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{harness::Shell, kit};
    use gpui::IntoElement;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn count_and_target_changes_keep_the_same_turn() {
        let mut shell = Shell::new("kit-pager", crate::fixtures::Seed::Empty);
        let pages = Rc::new(Cell::new([9, 9]));
        let shown = pages.clone();
        shell.show_preview(Rc::new(move |_, _, cx| {
            kit::v_flex()
                .pl(S)
                .children(["first", "second"].into_iter().enumerate().map(|(i, key)| {
                    let n = shown.get()[i];
                    let pages = shown.clone();
                    Pager::new(key, (n > 9).then_some(n - 1), (n < 11).then_some(n + 1))
                        .count(format!("Page {n}"))
                        .on_turn(kit::on_edit(cx, move |_, &at| {
                            let mut next = pages.get();
                            next[i] = at;
                            pages.set(next);
                        }))
                }))
                .into_any_element()
        }));
        let next = shell.expect_unclipped("id:first-next").center();
        shell.click_at(next);
        let second = shell.expect_unclipped("id:first-next").center();
        shell.click_at(next);
        let clicked = pages.get();
        let other = shell.expect_unclipped("id:second-next").center();
        for _ in 0..80 {
            shell.press("tab");
            if kit::probe::focused().is_some_and(|(bounds, _)| bounds.contains(&other)) {
                break;
            }
        }
        shell.press("enter enter enter");
        assert_eq!(
            (second, clicked, pages.get()),
            (next, [11, 9], [11, 11]),
            "a second click and repeated Enter keep turning the intended section forward"
        );
    }
}
