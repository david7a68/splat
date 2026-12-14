//! The save row of a settings form, and the one rule of how settings apply
//! (`docs/design-system.md`, How settings apply): a setting changes when the DM presses its form's
//! Save, or Ctrl+S; until then the form is a draft, the row says `Unsaved`, and `Discard` puts the
//! saved settings back. Everything on the row comes from the form's one `design::DraftState`: the
//! state word, whether Discard or Cancel shows, Save's weight and why it waits. The caller says
//! only who owns Ctrl+S and what a page lock hides. A row is built only for a registered
//! `crate::SettingsForm`, so a form with a save row is also in the rail's drafts, the close
//! guard and the close prompt, which read the same registration.
//!
//! A setting that cannot wait for a Save says so beside it, in the words of [`APPLIES_AT_ONCE`].
//!
//! ```ignore
//! kit::SaveRow::new(SettingsForm::Recording, "Save settings", &state)
//!     .key(true)
//!     .on_save(cx.listener(|root, _, _, cx| { … }))
//!     .on_discard(cx.listener(|root, _, _, cx| { … }))
//! ```
use super::{Button, OnClick, Status, status};
use crate::design::DraftState;
use crate::design::save_row::{NO_CHANGES, SaveWeight, SaveWord};
use crate::gui::kit::{h_flex, secondary_text, v_flex};
use crate::gui::theme::{Density, S, XS, colors};
use gpui::{
    App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div, prelude::*,
};

/// The first words of a setting that applies as the DM changes it, the one exception to the
/// rule, said beside the setting.
pub const APPLIES_AT_ONCE: &str = "Applies at once.";

/// A settings form's save row: its state and quiet `Discard` at the left, its Save at the right,
/// and under it, while the form has changes, why Save waits.
#[derive(IntoElement)]
#[must_use = "place it with the fields it saves"]
pub struct SaveRow {
    form: crate::SettingsForm,
    label: SharedString,
    state: Option<Status>,
    reload: Option<Button>,
    discard: bool,
    cancel: bool,
    primary: bool,
    blocked: Option<SharedString>,
    key: bool,
    reason: bool,
    on_save: Option<OnClick>,
    on_discard: Option<OnClick>,
    on_cancel: Option<OnClick>,
}

impl SaveRow {
    /// The row of `form`, whose draft is `state`: Save is `{id}-save` with `label`, Discard is
    /// `{id}-discard`, Cancel is `{id}-cancel` (the form's `SettingsForm::id`).
    pub fn new(
        form: crate::SettingsForm,
        label: impl Into<SharedString>,
        state: &DraftState<'_>,
    ) -> Self {
        Self {
            form,
            label: label.into(),
            state: match (form, state.word()) {
                // The review below this form can have changes of its own.
                (crate::SettingsForm::Packages, SaveWord::NoChanges) => Some(Status::new(
                    crate::gui::icons::OK,
                    "Selections saved",
                    colors().muted,
                )),
                (crate::SettingsForm::RunSettings, SaveWord::NoChanges) => Some(Status::new(
                    crate::gui::icons::OK,
                    "Run settings saved",
                    colors().muted,
                )),
                (
                    crate::SettingsForm::SessionFolder | crate::SettingsForm::CombatFolder(_),
                    SaveWord::NoChanges,
                ) => None,
                _ => Some(Status::of(&state.status())),
            },
            reload: None,
            discard: state.discard_shown(),
            cancel: state.cancel_shown(),
            primary: state.save_weight() == SaveWeight::Primary,
            blocked: state
                .save_blocked()
                .map(|why| SharedString::from(why.to_owned())),
            key: false,
            reason: state.discard_shown()
                || (form == crate::SettingsForm::Packages
                    && state.save_blocked() != Some(NO_CHANGES)),
            on_save: None,
            on_discard: None,
            on_cancel: None,
        }
    }

    /// A clean form can offer a fresh read beside its saved state.
    pub fn reload(mut self, button: Button) -> Self {
        self.reload = Some(button);
        self
    }

    /// Save shows `Ctrl+S` while the key is this form's (one owner on screen at a time).
    pub fn key(mut self, owns: bool) -> Self {
        self.key = owns;
        self
    }

    /// When several forms share the view, only the key owner can have a primary Save.
    pub fn shared_key(mut self, owns: bool) -> Self {
        self.primary &= owns;
        self.key(owns)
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

    event_handler!(on_save(&gpui::ClickEvent));

    event_handler!(on_discard(&gpui::ClickEvent));

    event_handler!(
        /// `Cancel`, while the form has no changes and its state offers it
        /// (`DraftState::cancels`): the form closes.
        on_cancel(&gpui::ClickEvent)
    );
}

impl RenderOnce for SaveRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let id = self.form.id();
        let packages = self.form == crate::SettingsForm::Packages;
        let density = if packages {
            Density::Read
        } else {
            Density::Scan
        };
        let save_id = SharedString::from(format!("{id}-save"));
        let mut save =
            Button::primary_when(self.primary, save_id, self.label).key_when("Ctrl+S", self.key);
        if matches!(
            self.form,
            crate::SettingsForm::SessionFolder | crate::SettingsForm::CombatFolder(_)
        ) {
            save = save.reserve_label("Save encounter folder");
        }
        let mut save = save.density(density).blocked(self.blocked.clone());
        if let Some(on_save) = self.on_save {
            save = save.on_click(move |event, window, cx| on_save(event, window, cx));
        }
        let discard = (self.discard).then(|| {
            let mut discard = Button::quiet(SharedString::from(format!("{id}-discard")), "Discard")
                .density(density);
            if let Some(on_discard) = self.on_discard {
                discard = discard.on_click(move |event, window, cx| on_discard(event, window, cx));
            }
            discard
        });
        let cancel = (self.cancel).then(|| {
            let mut cancel = Button::quiet(SharedString::from(format!("{id}-cancel")), "Cancel");
            if let Some(on_cancel) = self.on_cancel {
                cancel = cancel.on_click(move |event, window, cx| on_cancel(event, window, cx));
            }
            cancel
        });
        let row = h_flex()
            .when(packages, |row| row.flex_wrap())
            .gap(S)
            .py(XS)
            .children(self.state.as_ref().map(status))
            .children(discard)
            .children(cancel)
            .children(self.reload)
            .child(div().flex_1())
            .child(save);
        let mut column = v_flex().child(row);
        if self.reason
            && let Some(words) = self.blocked
        {
            let reason = secondary_text(words);
            column = if packages {
                column.child(div().flex().justify_end().child(reason))
            } else {
                column.child(reason)
            };
        }
        column
    }
}
