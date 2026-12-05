//! The save row of a settings form, and the one rule of how settings apply
//! (`docs/design-system.md`, How settings apply): a setting changes when the DM presses its form's
//! Save, or Ctrl+S; until then the form is a draft, the row says `Unsaved`, and `Discard` puts the
//! saved settings back. Everything on the row comes from the form's one `design::DraftState`: the
//! state word, whether Discard shows, Save's weight and why it waits. The caller says only who owns
//! Ctrl+S and what a page lock hides.
//!
//! A setting that cannot wait for a Save says so beside it, in the words of [`APPLIES_AT_ONCE`].
//!
//! ```ignore
//! kit::SaveRow::new("recording-settings", "Save settings", &state)
//!     .key(true)
//!     .on_save(cx.listener(|root, _, _, cx| { … }))
//!     .on_discard(cx.listener(|root, _, _, cx| { … }))
//! ```
use super::{Button, OnClick, Status, status};
use crate::design::DraftState;
use crate::design::save_row::SaveWeight;
use crate::gui::theme::{S, Type, XS, colors};
use gpui::{
    App, ClickEvent, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::*,
};
use std::rc::Rc;

/// The first words of a setting that applies as the DM changes it, the one exception to the
/// rule, said beside the setting.
pub const APPLIES_AT_ONCE: &str = "Applies at once.";

/// A settings form's save row: its state and quiet `Discard` at the left, its Save at the right,
/// and under it, while the form has changes, why Save waits.
#[derive(IntoElement)]
#[must_use = "put it under the form's fields"]
pub struct SaveRow {
    id: SharedString,
    label: SharedString,
    state: Status,
    changed: bool,
    discard: bool,
    primary: bool,
    blocked: Option<SharedString>,
    key: bool,
    reason: bool,
    on_save: Option<OnClick>,
    on_discard: Option<OnClick>,
}

impl SaveRow {
    /// The row of the form whose draft is `state`: Save is `{id}-save` with `label`, Discard is
    /// `{id}-discard`.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        state: &DraftState<'_>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state: Status::of(&state.status()),
            changed: state.discard_shown(),
            discard: state.discard_shown(),
            primary: state.save_weight() == SaveWeight::Primary,
            blocked: state
                .save_blocked()
                .map(|why| SharedString::from(why.to_owned())),
            key: false,
            reason: true,
            on_save: None,
            on_discard: None,
        }
    }

    /// Save shows `Ctrl+S` while the key is this form's (one owner on screen at a time).
    pub fn key(mut self, owns: bool) -> Self {
        self.key = owns;
        self
    }

    /// A lock of the page (a run, an open draft elsewhere) that its own place says: Discard
    /// hides while it holds.
    pub fn discard_locked(mut self, locked: bool) -> Self {
        self.discard &= !locked;
        self
    }

    /// The lock's sentence is said once at the tab's top: the row does not repeat why Save
    /// waits.
    pub fn reason_said_above(mut self, said: bool) -> Self {
        self.reason &= !said;
        self
    }

    pub fn on_save(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_save = Some(Rc::new(handler));
        self
    }

    pub fn on_discard(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_discard = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SaveRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let save_id = SharedString::from(format!("{}-save", self.id));
        let save = if self.primary {
            Button::primary(save_id, self.label)
        } else {
            Button::secondary(save_id, self.label)
        };
        let save = if self.key { save.key("Ctrl+S") } else { save };
        let mut save = save.blocked(self.blocked.clone());
        if let Some(on_save) = self.on_save {
            save = save.on_click(move |event, window, cx| on_save(event, window, cx));
        }
        let discard = (self.discard).then(|| {
            let mut discard = Button::quiet(
                SharedString::from(format!("{}-discard", self.id)),
                "Discard",
            );
            if let Some(on_discard) = self.on_discard {
                discard = discard.on_click(move |event, window, cx| on_discard(event, window, cx));
            }
            discard
        });
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(S)
            .py(XS)
            .child(status(&self.state))
            .children(discard)
            .child(div().flex_1())
            .child(save);
        let reason = (self.changed && self.reason)
            .then_some(self.blocked)
            .flatten()
            .map(|words| super::text(Type::Small, colors().muted, words));
        div().flex().flex_col().child(row).children(reason)
    }
}
