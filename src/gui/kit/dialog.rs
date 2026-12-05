//! A modal dialog (`design::dialog`, `dialog_actions`), for the brief's modal tasks only (closing
//! with unsaved work, the copy dialog, a confirm that loses data).
//!
//! Its look: a raised layer `XXL` from the window's top, `FORM_WIDTH` wide at most, a dim backdrop
//! that takes every press, the title in `Section` type, the body, then one action line: the
//! destructive action at the left, then at least `L`, then the safe action and the commit at the
//! right, commit last. When it opens, the keyboard goes to its first action at the right that is
//! not the primary commit, the safe one, so Enter keeps the DM's work (`Keep editing`); with no
//! such action the frame takes it. Tab and Shift+Tab stay inside it (gpui-component's focus trap,
//! which the window root's Tab honours); Escape is the safe action (`on_escape`). Draw it as the
//! last child of the page or the root while it is open; it covers the window wherever it is drawn.
use crate::gui::theme::{
    DIALOG_INSET, FORM_WIDTH, HAIRLINE_WIDTH, L, RADIUS_LAYER, S, Type, XS, colors,
};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    point, prelude::*, px,
};
use gpui_component::FocusTrapElement;
use std::rc::Rc;

/// The Escape of the dialog drawn in this frame, so the root's Escape reaches it wherever the
/// keyboard is (`escape_open_dialog`).
#[derive(Default)]
pub struct OpenDialog(Option<super::OnAct>);

impl gpui::Global for OpenDialog {}

/// Forget the last frame's dialog (the root calls it as each frame starts).
pub fn begin_frame(cx: &mut App) {
    cx.set_global(OpenDialog::default());
}

/// Run the open dialog's Escape; true when a dialog took it. The root's Escape calls it first,
/// after an open menu.
pub fn escape_open_dialog(window: &mut Window, cx: &mut App) -> bool {
    let escape = cx
        .try_global::<OpenDialog>()
        .and_then(|open| open.0.clone());
    match escape {
        Some(escape) => {
            // After the current update: the handler usually changes the view that is handling
            // Escape now (the root).
            window.defer(cx, move |window, cx| escape(window, cx));
            true
        }
        None => false,
    }
}

/// A full-window layer that is not a `Dialog` (a figure full size, `kit::markdown`) takes the
/// root's Escape with `escape`, and blocks what a dialog blocks, in the frame it is drawn in.
pub fn open_layer(cx: &mut App, escape: super::OnAct) {
    cx.set_global(OpenDialog(Some(escape)));
}

/// Whether a kit dialog was drawn in the last frame.
pub fn any_open(cx: &App) -> bool {
    cx.try_global::<OpenDialog>()
        .is_some_and(|open| open.0.is_some())
}

/// `Dialog::new("unsaved-on-close", "Unsaved changes").child(...).destructive(...).action(keep)
///     .action(commit).on_escape(...)`.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    body: Vec<AnyElement>,
    destructive: Option<super::Button>,
    actions: Vec<super::Button>,
    on_escape: Option<super::OnAct>,
    initial_focus: Option<FocusHandle>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: Vec::new(),
            destructive: None,
            actions: Vec::new(),
            on_escape: None,
            initial_focus: None,
        }
    }

    /// The action that loses data, at the line's left.
    pub fn destructive(mut self, action: super::Button) -> Self {
        self.destructive = Some(action);
        self
    }

    /// An action at the line's right, in reading order: the safe action first, the commit last.
    pub fn action(mut self, action: super::Button) -> Self {
        self.actions.push(action);
        self
    }

    /// Give the keyboard to a list or field when the dialog opens.
    pub fn initial_focus(mut self, focus: FocusHandle) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    /// What Escape does: the safe action's handler.
    pub fn on_escape(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_escape = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

/// The dialog's kept keyboard focus (its frame's, and its safe action's), and whether it has
/// taken the keyboard yet.
struct Keyboard {
    focus: FocusHandle,
    safe: FocusHandle,
    taken: bool,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let keyboard = window.use_keyed_state(self.id.clone(), cx, |_, cx| Keyboard {
            focus: cx.focus_handle(),
            safe: cx.focus_handle(),
            taken: false,
        });
        let focus = keyboard.read(cx).focus.clone();
        let safe = keyboard.read(cx).safe.clone();
        // The safe action: the first at the right that is not the commit.
        let safe_at = self.actions.iter().position(|action| !action.is_primary());
        let actions: Vec<super::Button> = self
            .actions
            .into_iter()
            .enumerate()
            .map(|(at, action)| {
                if Some(at) == safe_at {
                    action.focus_handle(&safe)
                } else {
                    action
                }
            })
            .collect();
        if !keyboard.read(cx).taken {
            keyboard.update(cx, |keyboard, _| keyboard.taken = true);
            let first = self.initial_focus.as_ref().unwrap_or(if safe_at.is_some() {
                &safe
            } else {
                &focus
            });
            window.focus(first, cx);
        }
        let viewport = window.viewport_size();
        let width = (viewport.width - DIALOG_INSET * 2.0).min(FORM_WIDTH);
        // Escape reaches the dialog through the root's order only (`escape_open_dialog`), after an
        // open menu: a listener of its own would also close it on the Escape that closed the
        // menu.
        cx.set_global(OpenDialog(
            self.on_escape
                .clone()
                .or_else(|| Some(std::rc::Rc::new(|_: &mut Window, _: &mut App| {}))),
        ));
        let line = div()
            .flex()
            .flex_row()
            .items_center()
            .pt(S)
            .when_some(self.destructive, |line, action| {
                line.child(action).child(div().w(L).flex_none())
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .justify_end()
                    .items_center()
                    .gap(S)
                    .children(actions),
            );
        let frame = div()
            .id(self.id.clone())
            .track_focus(&focus)
            .role(gpui::Role::Dialog)
            .aria_label(self.title.clone())
            .flex()
            .flex_col()
            .gap(XS)
            .w(width)
            .max_h(viewport.height - DIALOG_INSET * 2.0)
            .p(L)
            .bg(c.raised)
            .border(HAIRLINE_WIDTH)
            .border_color(c.rule)
            .rounded(RADIUS_LAYER)
            .shadow_lg()
            .child(super::text::text(Type::Section, c.text, self.title.clone()))
            .child(
                div()
                    .id(ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        SharedString::new_static("body"),
                    ))
                    .flex()
                    .flex_col()
                    .gap(XS)
                    .overflow_y_scroll()
                    .children(self.body),
            )
            .child(line)
            .focus_trap(
                ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    SharedString::new_static("trap"),
                ),
                &focus,
            );
        let backdrop = div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(self.id),
                SharedString::new_static("backdrop"),
            ))
            .w(viewport.width)
            .h(viewport.height)
            .bg(c.backdrop)
            .occlude();
        // Tests: text painted before the backdrop is covered (`kit::covered`).
        #[cfg(test)]
        let backdrop = super::covered(backdrop);
        deferred(
            anchored().position(point(px(0.0), px(0.0))).child(
                backdrop
                    // Ctrl+F finds only in the dialog while it is open (`kit::find`).
                    .child(super::find::layer_start())
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(DIALOG_INSET)
                    .child(super::surface::raised(frame)),
            ),
        )
        .with_priority(2)
    }
}
