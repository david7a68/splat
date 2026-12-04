//! A tile's settings: the contract's hook for a kind that has some (a section tile's note and
//! heading, a quick-action tile's actions). `Settings` in Arrange mode, or `Add tile` for a kind
//! with settings, opens a dialog with the kind's own form (`tiles::settings_form`). The draft
//! holds its tile as it was (`DmScreen::pending`); `Save` commits it (`DmScreen::commit_pending`),
//! which writes only while the tile is as held, so the result and its Undo are the page's. When
//! the tile changed since (a sync), the dialog stays open and says so, with `Keep editing` (the
//! hold now holds the tile as it is, so a second Save replaces those settings) and `Discard`;
//! when the tile is gone, only `Discard`. `Cancel` and Escape write nothing. The form is small,
//! so its words stay unsaved until its own `Save` (AGENTS.md, Saved work stays saved). The
//! dialog is Arrange mode's (`super::Form`): when Arrange ends, it goes with its words.
use super::{Form, arrange, tiles};
use crate::gui::theme::{Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{OnTile, Reason, SettingsDraft, TileKey, Why};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, div};

/// The settings dialog open, as the mode holds it now (for drawing).
fn shown(root: &SplatRoot) -> Option<&Open> {
    match root.pages.screen.mode.last().form()? {
        Form::Settings(open) => Some(open),
        Form::Rename(_) => None,
    }
}

/// The draft of the settings dialog open, for its form to draw (`tiles::settings_form`).
pub(super) fn draft(root: &SplatRoot) -> Option<&tiles::Draft> {
    shown(root).map(|open| open.draft.draft())
}

/// The draft of the settings dialog open at this event, for its form's fields to change
/// (`super::mode`): with Arrange ended there is none.
pub(super) fn draft_mut<'r>(
    root: &'r mut SplatRoot,
    window: &Window,
    cx: &gpui::App,
) -> Option<&'r mut tiles::Draft> {
    match super::mode(root, window, cx).form_mut()? {
        Form::Settings(open) => {
            open.refused = None;
            Some(open.draft.draft_mut())
        }
        Form::Rename(_) => None,
    }
}

/// The one way a kind's settings form gets a handler: `change` takes the draft of the settings
/// dialog open at the event (`draft_mut`), and nothing else of the app; with no dialog open
/// (Arrange ended, or waits for its file) nothing changes. Then the window draws again.
pub(super) fn on_draft<E: ?Sized + 'static>(
    cx: &Context<SplatRoot>,
    change: impl Fn(&mut tiles::Draft, &E) + 'static,
) -> impl Fn(&E, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |root, event: &E, window, cx| {
        if let Some(draft) = draft_mut(root, window, cx) {
            change(draft, event);
        }
        cx.notify();
    })
}

/// A settings dialog that is open: the draft with its hold, and why its last Save was refused,
/// while that is said.
pub(crate) struct Open {
    title: String,
    pub(super) draft: SettingsDraft<tiles::Draft>,
    refused: Option<Reason>,
}

impl Open {
    /// The file reads again: a refusal for a file that could not be read ends with that fault.
    pub(super) fn read_again(&mut self) {
        if self.refused == Some(Reason::Unreadable) {
            self.refused = None;
        }
    }
}

/// Open the settings of the tile `key` names, in Arrange mode: true when its kind has any.
pub(super) fn open(
    root: &mut SplatRoot,
    key: &TileKey,
    title: String,
    window: &Window,
    cx: &gpui::App,
) -> bool {
    if !arrange::acts_on(root, window, cx, key.grid()) {
        return false;
    }
    let Some(draft) = root
        .app
        .screen
        .pending(key.clone(), |tile| tiles::Draft::of(&tile.kind))
    else {
        return false;
    };
    super::mode(root, window, cx).open(Form::Settings(Open {
        title,
        draft,
        refused: None,
    }))
}

/// Why a dialog's commit was refused, in its words; `thing` names its target (`tile`, `grid`).
pub(super) fn refusal(reason: &Reason, thing: &str) -> kit::Message {
    let (tone, words) = match reason {
        Reason::Gone => (
            kit::Tone::Warning,
            format!("This {thing} is no longer in DM screen.json."),
        ),
        Reason::Changed => (
            kit::Tone::Warning,
            format!("This {thing} changed in DM screen.json since you opened it."),
        ),
        Reason::Rule(Why::BlankName) => (kit::Tone::Error, "Give it a name.".to_owned()),
        Reason::Rule(_) => (
            kit::Tone::Error,
            "Not saved. This change does not fit the grid.".to_owned(),
        ),
        Reason::Unreadable => (
            kit::Tone::Error,
            "Not saved. Splat cannot read DM screen.json.".to_owned(),
        ),
        Reason::ChangedOutside | Reason::NotSaved(_) => (
            kit::Tone::Error,
            "Not saved. The page’s footer says why.".to_owned(),
        ),
    };
    kit::Message::new(tone, words)
}

/// The settings dialog, while one is open.
pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let open = shown(root)?;
    let title = format!("{} settings", open.title);
    let waits = open.draft.draft().kind().err();
    let refused = open.refused.clone();
    let form = tiles::settings_form(root, window, cx)?;
    let entity = cx.entity().downgrade();
    let c = colors();
    let mut dialog = kit::Dialog::new("screen-settings", title).child(form);
    if let Some(reason) = waits {
        dialog = dialog.child(div().child(kit::text(Type::Small, c.muted, reason)));
    }
    let discard = || {
        kit::Button::destructive("screen-settings-discard", "Discard")
            .density(crate::gui::theme::Density::Read)
            .on_click(cx.listener(|root, _, window, cx| {
                arrange::close(root, window, cx);
            }))
    };
    // A refusal's choices are the message's (`kit::Message`): they start at its text, the safe
    // one first, then `L` before `Discard`.
    match &refused {
        Some(reason @ Reason::Changed) => {
            let keep = kit::Button::secondary("screen-settings-keep", "Keep editing")
                .density(crate::gui::theme::Density::Read)
                .on_click(cx.listener(|root, _, window, cx| {
                    if let Some(Form::Settings(open)) = super::mode(root, window, cx).form_mut() {
                        open.refused = None;
                    }
                    cx.notify();
                }));
            dialog = dialog.child(
                refusal(reason, "tile")
                    .actions_under()
                    .action(keep)
                    .destructive(discard()),
            );
        }
        Some(reason @ (Reason::Gone | Reason::Rule(Why::OtherKind))) => {
            dialog = dialog.child(
                refusal(reason, "tile")
                    .actions_under()
                    .destructive(discard()),
            );
        }
        other => {
            if let Some(reason) = other {
                dialog = dialog.child(refusal(reason, "tile"));
            }
            dialog = dialog
                .action(
                    kit::Button::secondary("screen-settings-cancel", "Cancel").on_click(
                        cx.listener(|root, _, window, cx| {
                            arrange::close(root, window, cx);
                        }),
                    ),
                )
                .action(
                    kit::Button::primary("screen-settings-save", "Save")
                        .blocked(waits)
                        .on_click(cx.listener(|root, _, window, cx| save(root, window, cx))),
                );
        }
    }
    Some(
        dialog
            .on_escape(move |window, cx| {
                let _ = entity.update(cx, |root, cx| arrange::close(root, window, cx));
            })
            .into_any_element(),
    )
}

/// Commit the draft: the dialog closes when it was written (or changed nothing), and stays open
/// with why when it was refused. With Arrange ended there is no dialog and nothing to write.
fn save(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let ground = super::ground(root, window, cx);
    let mode = root.pages.screen.mode.at(&ground, &root.app.screen);
    let Some(Form::Settings(open)) = mode.form_mut() else {
        return;
    };
    let Ok(kind) = open.draft.draft().kind() else {
        return;
    };
    match root
        .app
        .screen
        .commit_pending(&mut open.draft, OnTile::Settings(kind))
    {
        Ok(_) => {
            mode.close();
        }
        Err(reason) => open.refused = Some(reason),
    }
    cx.notify();
}
