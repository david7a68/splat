use super::button::element_name;
use super::target;
use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    Density, ICON_SLOT, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    Stateful, Styled, Window, div, prelude::*,
};
use std::rc::Rc;

pub fn caret(open: bool) -> &'static str {
    if open { icons::DOWN } else { icons::NEXT }
}

fn row(
    id: ElementId,
    name: SharedString,
    open: bool,
    slot: Pixels,
    content: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    let arrow = div()
        .icon_font(Type::Small)
        .w(slot)
        .flex_none()
        .child(SharedString::new_static(caret(open)));
    #[cfg(test)]
    let arrow = target(arrow, format!("Fold caret: {name}"));
    let row = super::flex_row()
        .id(id.clone())
        .items_center()
        .min_h(MIN_TARGET)
        .rounded(RADIUS_CONTROL)
        .text_color(colors().muted)
        .aria_expanded(open)
        .child(arrow);
    let row = super::named_target(content(row), gpui::Role::Button, name);
    target(row, element_name(&id))
}

pub(super) fn title(words: AnyElement, toggle: Option<(Pixels, AnyElement)>) -> AnyElement {
    div()
        .relative()
        .w_full()
        .pl(MIN_TARGET)
        .child(words)
        .when_some(toggle, |row, (line, control)| {
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top((line - MIN_TARGET) / 2.0)
                    .child(control),
            )
        })
        .into_any_element()
}

type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct FoldHeading {
    id: ElementId,
    name: SharedString,
    open: bool,
    small: bool,
    blocked: Option<SharedString>,
    focus: Option<gpui::FocusHandle>,
    on_toggle: Option<OnToggle>,
    body: Vec<AnyElement>,
}

impl FoldHeading {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            open,
            small: false,
            blocked: None,
            focus: None,
            on_toggle: None,
            body: Vec::new(),
        }
    }

    properties! { small, blocked(reason), }

    pub fn focus_handle(mut self, focus: Option<gpui::FocusHandle>) -> Self {
        self.focus = focus;
        self
    }

    pub(super) fn open(&self) -> bool {
        self.open
    }

    pub(super) fn in_row(self) -> Stateful<Div> {
        super::row_control(row(
            self.id,
            self.name,
            self.open,
            Type::Small.size_px(),
            |row| row.justify_center(),
        ))
        .cursor_pointer()
        .hover(|s| s.text_color(colors().text))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if let Some(toggle) = &self.on_toggle {
                toggle(&!self.open, window, cx);
            }
        })
    }

    event_handler!(on_toggle(&bool));
}

impl ParentElement for FoldHeading {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for FoldHeading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let own = || super::focus::own_handle(&self.id, window, cx);
        let keyboard = self.focus.unwrap_or_else(own);
        let slot = if self.small {
            Type::Small.size_px() + XS
        } else {
            ICON_SLOT
        };
        let toggle = self.on_toggle;
        let heading = row(self.id, self.name, open, slot, |row| {
            row.children(self.body)
        })
        .min_h(Density::Read.control())
        .pr(XS);
        let ring = super::focus::Ring::Border;
        super::button::action(
            heading,
            keyboard,
            ring,
            self.blocked,
            window,
            cx,
            |heading| {
                let Some(toggle) = toggle else {
                    return heading;
                };
                let press = toggle.clone();
                heading
                    .cursor_pointer()
                    .hover(|s| s.bg(colors().hover))
                    .on_click(move |_, window, cx| press(&!open, window, cx))
                    .on_key_down(move |event, window, cx| {
                        let to = match event.keystroke.key.as_str() {
                            "left" if !event.keystroke.modifiers.modified() => false,
                            "right" if !event.keystroke.modifiers.modified() => true,
                            _ => return,
                        };
                        cx.stop_propagation();
                        if to != open {
                            toggle(&to, window, cx);
                        }
                    })
            },
        )
    }
}
