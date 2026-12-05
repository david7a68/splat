//! A fold heading: a list group's heading that folds the group's rows away and opens them again.
//! A caret before the heading's own words points down while open and right while folded. A press,
//! Enter or Space toggles it; Left folds and Right opens. The caller keeps whether it is open (the
//! World list keeps it per campaign in the window) and draws the rows only while it is open.
//!
//! ```ignore
//! kit::FoldHeading::new(("world-fold", at), "NPCs", open)
//!     .on_toggle(cx.listener(|root, open: &bool, _, cx| { … }))
//!     .child(kit::label("NPCs", 3))
//! ```
use super::button::element_name;
use super::target;
use crate::gui::icons;
use crate::gui::theme::{ICON_SLOT, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, colors};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::*,
};
use std::rc::Rc;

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
    /// The heading `name` (its accessible name and test target), open or folded.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            open,
            on_toggle: None,
            body: Vec::new(),
        }
    }

    /// The DM opened (`true`) or folded the group.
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
        let heading = div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .items_center()
            .min_h(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(self.name.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c.hover))
            .child(
                div()
                    .icon_font(Type::Small)
                    .text_color(c.muted)
                    .w(ICON_SLOT)
                    .flex_none()
                    .child(SharedString::new_static(if open {
                        icons::DOWN
                    } else {
                        icons::NEXT
                    })),
            )
            .children(self.body)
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
        let heading =
            super::focus::tab_stop(heading, &keyboard, super::focus::Ring::Border, window, cx);
        let heading = target(heading, self.name.clone());
        target(heading, element_name(&self.id))
    }
}
