//! A fold heading: a list group's heading that folds the group's rows away and opens them again.
//! A caret before the heading's own words points down while open and right while folded. A press,
//! Enter or Space toggles it; Left folds and Right opens. The caller keeps whether it is open (the
//! World list keeps it per campaign in the window) and draws the rows only while it is open.
//!
//! ```ignore
//! kit::FoldHeading::new(("world-fold", at), "NPCs", open)
//!     .on_toggle(cx.listener(|root, open: &bool, _, cx| { … }))
//!     .child(kit::text::group_label("NPCs", 3))
//! ```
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

/// The same directions for a heading and for an independent toggle button.
pub fn caret(open: bool) -> &'static str {
    if open { icons::DOWN } else { icons::NEXT }
}

/// The whole row folds. Put the caret first, before any title, count or warning.
/// The caller supplies the focus and the action, including any blocked state.
pub(super) fn header(
    id: ElementId,
    name: SharedString,
    open: bool,
    content: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    row(id, name, open, ICON_SLOT, content)
}

/// A small heading whose content does not need to line up with a list's icon column.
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

/// Reserve the same column when a section is empty or its title is being edited.
/// The words set the height even when the first line is shorter than the target.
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

    pub(super) fn open(&self) -> bool {
        self.open
    }

    /// The tree owns the keyboard and hover fill. Only the arrow brightens here.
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
