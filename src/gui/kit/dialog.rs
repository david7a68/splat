//! A modal dialog (`design::dialog`, `dialog_actions`), for the brief's modal tasks only (closing
//! with unsaved work, the copy dialog, a confirm that loses data).
//!
//! Its look: a raised layer `XXL` from the window's top, `FORM_WIDTH` wide by default, a dim backdrop
//! that takes every press, the title in `Section` type, the body, then one action line. The safe
//! action comes first, then the commit, then `L` and any destructive action.
//! When it opens, the keyboard goes to its first action that is
//! not the primary commit, the safe one, so Enter keeps the DM's work (`Keep editing`); with no
//! such action the frame takes it. Tab and Shift+Tab stay inside it (gpui-component's focus trap,
//! which the window root's Tab honours); Escape is the safe action (`on_escape`). Draw it as the
//! last child of the page or the root while it is open; it covers the window wherever it is drawn.
use crate::gui::theme::{DIALOG_INSET, FORM_WIDTH, L, S, Type, XS, colors};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    point, prelude::*, px,
};
use gpui_component::FocusTrapElement;
use std::rc::Rc;

// The Escape of the dialog drawn in this window's frame, so the root's Escape reaches it wherever
// the keyboard is (`escape_open_dialog`), is the window's (`kit::layer::Layers::dialog`): each
// frame starts with none (`kit::layer::begin_frame`).

/// Run the window's open dialog's Escape; true when a dialog took it. The root's Escape calls it
/// first, after an open menu.
pub fn escape_open_dialog(window: &mut Window, cx: &mut App) -> bool {
    let escape = super::layer::get(window, cx).and_then(|layers| layers.dialog.clone());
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
/// root's Escape with `escape`, and blocks what a dialog blocks, in the window and the frame it is
/// drawn in.
pub fn open_layer(window: &Window, cx: &mut App, escape: super::OnAct) {
    super::layer::of(window, cx).dialog = Some(escape);
}

/// Whether a kit dialog was drawn in the window's last frame.
pub fn any_open(window: &Window, cx: &App) -> bool {
    super::layer::get(window, cx).is_some_and(|layers| layers.dialog.is_some())
}

/// `Dialog::new("unsaved-on-close", "Unsaved changes").child(...).destructive(...).action(keep)
///     .action(commit).on_escape(...).present(window, cx)`.
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    width: gpui::Pixels,
    review_height: Option<gpui::Pixels>,
    body: Vec<AnyElement>,
    destructive: Vec<super::Button>,
    actions: Vec<super::Button>,
    on_escape: Option<super::OnAct>,
    on_save: Option<super::OnAct>,
    initial_focus: Option<FocusHandle>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            width: FORM_WIDTH,
            review_height: None,
            body: Vec::new(),
            destructive: Vec::new(),
            actions: Vec::new(),
            on_escape: None,
            on_save: None,
            initial_focus: None,
        }
    }

    /// Choose the foreground action while the page is built. A dialog can be
    /// opened by a page or by the shell. Only the last (topmost) one owns it.
    pub fn present(self, window: &Window, cx: &mut App) -> AnyElement {
        super::layer::of(window, cx).primary = self
            .actions
            .iter()
            .rev()
            .find(|action| action.is_primary())
            .map_or(super::button::Primary::Taken, |action| {
                super::button::Primary::Reserved(action.element_id().clone())
            });
        Presented(self).into_any_element()
    }

    /// Give a comparison more space, within the window's insets.
    pub fn wide(mut self, width: gpui::Pixels) -> Self {
        self.width = width;
        self
    }

    /// While a filter changes the results, keep the body the same height
    /// and anchor the safe action at the start, even when a commit disappears.
    pub(crate) fn stable_review(mut self, height: gpui::Pixels) -> Self {
        self.review_height = Some(height);
        self
    }

    /// The action that loses data, last with a separate gap.
    pub fn destructive(mut self, action: super::Button) -> Self {
        self.destructive.push(action);
        self
    }

    /// An action in reading order, safe action first and then the commit.
    pub fn action(mut self, action: super::Button) -> Self {
        if action.is_destructive() {
            return self.destructive(action);
        }
        self.actions.push(action);
        self
    }

    /// Give the keyboard to a list or field when the dialog opens.
    pub fn initial_focus(mut self, focus: FocusHandle) -> Self {
        self.initial_focus = Some(focus);
        self
    }

    event_handler!(
        /// Only a form with an explicit Save can claim Ctrl+S inside the dialog.
        on_save()
    );

    event_handler!(
        /// What Escape does: the safe action's handler.
        on_escape()
    );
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

#[derive(IntoElement)]
struct Presented(Dialog);

impl RenderOnce for Presented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.0.draw(window, cx)
    }
}

impl Dialog {
    fn draw(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let keyboard = window.use_keyed_state(self.id.clone(), cx, |_, cx| Keyboard {
            focus: cx.focus_handle(),
            safe: cx.focus_handle(),
            taken: false,
        });
        let focus = keyboard.read(cx).focus.clone();
        let safe = keyboard.read(cx).safe.clone();
        // Give the keyboard to the first safe action.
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
        let width = (viewport.width - DIALOG_INSET * 2.0).min(self.width);
        let body_id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "body".into());
        let scroll = window
            .use_keyed_state(body_id.clone(), cx, |_, _| gpui::ScrollHandle::new())
            .read(cx)
            .clone();
        // Escape reaches the dialog through the root's order only (`escape_open_dialog`), after an
        // open menu: a listener of its own would also close it on the Escape that closed the
        // menu.
        super::layer::of(window, cx).dialog = Some(
            self.on_escape
                .clone()
                .unwrap_or_else(|| std::rc::Rc::new(|_: &mut Window, _: &mut App| {})),
        );
        let line = super::outcome::choices(actions, self.destructive)
            .flex_none()
            .pt(S)
            .when(self.review_height.is_none(), |line| line.justify_end());
        let body = super::scroll::reading(
            body_id,
            &scroll,
            super::v_flex().gap(XS).children(self.body),
            self.review_height.is_some(),
            window,
            cx,
        );
        let body = match self.review_height {
            Some(height) => div()
                .h(height)
                .min_h_0()
                .flex_shrink(1.)
                .child(body)
                .into_any_element(),
            None => body.into_any_element(),
        };
        let frame = super::menu::raised()
            .id(self.id.clone())
            .track_focus(&focus)
            .when_some(self.on_save, |frame, save| {
                frame.on_action(move |_: &crate::gui::Save, window, cx| save(window, cx))
            })
            .role(gpui::Role::Dialog)
            .aria_label(self.title.clone())
            .flex()
            .flex_col()
            .gap(XS)
            .w(width)
            .max_h(viewport.height - DIALOG_INSET * 2.0)
            .p(L)
            .child(super::text::text(Type::Section, c.text, self.title.clone()))
            .child(body)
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
