use super::button::element_name;
use super::target;
use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{ICON_SLOT, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XS, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    Stateful, Styled, Window, div, prelude::*,
};
use std::rc::Rc;

pub fn caret(open: bool) -> &'static str {
    if open { icons::DOWN } else { icons::NEXT }
}

pub(super) fn header(
    id: ElementId,
    name: SharedString,
    open: bool,
    content: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    row(id, name, open, ICON_SLOT, content)
}

pub fn compact_header(
    id: ElementId,
    name: SharedString,
    open: bool,
    label: impl IntoElement,
) -> Stateful<Div> {
    row(id, name, open, Type::Small.size_px() + XS, |row| {
        row.child(label)
    })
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
    on_toggle: Option<OnToggle>,
    body: Vec<AnyElement>,
}

impl FoldHeading {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            open,
            on_toggle: None,
            body: Vec::new(),
        }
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

    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for FoldHeading {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for FoldHeading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let open = self.open;
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
        let (press, key) = (self.on_toggle.clone(), self.on_toggle);
        let heading = header(self.id, self.name, open, |row| row.children(self.body))
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .on_click(move |_, window, cx| {
                if let Some(toggle) = &press {
                    toggle(&!open, window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                let to = match event.keystroke.key.as_str() {
                    "left" if !event.keystroke.modifiers.modified() => false,
                    "right" if !event.keystroke.modifiers.modified() => true,
                    _ => return,
                };
                cx.stop_propagation();
                if to != open
                    && let Some(toggle) = &key
                {
                    toggle(&to, window, cx);
                }
            });
        super::focus::tab_stop(heading, &keyboard, super::focus::Ring::Border, window, cx)
    }
}
