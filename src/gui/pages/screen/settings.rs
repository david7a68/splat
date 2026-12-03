//! A tile's settings: the contract's hook for a kind that has some (a section tile's note and
//! heading, a quick-action tile's actions). `Settings` in Arrange mode, or `Add tile` for a kind
//! with settings, opens a dialog with the kind's own form (`tiles::settings_form`). The DM
//! screen issues the draft (`DmScreen::draft_settings`), bound to its tile as it was; `Save`
//! hands it back (`DmScreen::save_settings`), which writes it only while the tile is as the
//! draft began, so the result and its Undo are the page's. When the tile changed since (a
//! sync), the dialog stays open and says so, with `Keep editing` (a second Save replaces those
//! settings) and `Discard`; when the tile is gone, only `Discard`. `Cancel` and Escape write
//! nothing. The form is small, so its words stay unsaved until its own `Save` (AGENTS.md, Saved
//! work stays saved).
use super::tiles;
use crate::gui::theme::{Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{DraftRefused, SettingsDraft, TileKey};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, div};

/// A settings dialog that is open: the draft the DM screen issued, and why its last Save was
/// refused, while that is said.
pub(crate) struct Open {
    title: String,
    pub(super) draft: SettingsDraft<tiles::Draft>,
    refused: Option<DraftRefused>,
}

/// Open the settings of the tile `key` names: true when its kind has any.
pub(super) fn open(root: &mut SplatRoot, key: &TileKey, title: String) -> bool {
    let Some(draft) = root.app.screen.draft_settings(key, tiles::Draft::of) else {
        return false;
    };
    root.pages.screen.settings = Some(Open {
        title,
        draft,
        refused: None,
    });
    true
}

/// The settings dialog, while one is open.
pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let open = root.pages.screen.settings.as_ref()?;
    let title = format!("{} settings", open.title);
    let waits = open.draft.draft().kind().err();
    let refused = open.refused;
    let form = tiles::settings_form(root, window, cx)?;
    let entity = cx.entity().downgrade();
    let c = colors();
    let mut dialog = kit::Dialog::new("screen-settings", title).child(form);
    if let Some(reason) = waits {
        dialog = dialog.child(div().child(kit::text(Type::Small, c.muted, reason)));
    }
    match refused {
        Some(DraftRefused::Changed) => {
            dialog = dialog
                .child(kit::Message::new(
                    kit::Tone::Warning,
                    "These settings changed in DM screen.json since you opened them.",
                ))
                .action(
                    kit::Button::secondary("screen-settings-keep", "Keep editing").on_click(
                        cx.listener(|root, _, _, cx| {
                            if let Some(open) = &mut root.pages.screen.settings {
                                open.refused = None;
                            }
                            cx.notify();
                        }),
                    ),
                )
                .destructive(
                    kit::Button::destructive("screen-settings-discard", "Discard")
                        .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
                );
        }
        Some(DraftRefused::Gone) => {
            dialog = dialog
                .child(kit::Message::new(
                    kit::Tone::Warning,
                    "This tile is no longer in DM screen.json.",
                ))
                .destructive(
                    kit::Button::destructive("screen-settings-discard", "Discard")
                        .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
                );
        }
        Some(DraftRefused::NotWritten) | None => {
            dialog = dialog
                .action(
                    kit::Button::secondary("screen-settings-cancel", "Cancel")
                        .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
                )
                .action(
                    kit::Button::primary("screen-settings-save", "Save")
                        .blocked(waits)
                        .on_click(cx.listener(|root, _, _, cx| save(root, cx))),
                );
            if refused == Some(DraftRefused::NotWritten) {
                dialog = dialog.child(kit::Message::new(
                    kit::Tone::Error,
                    "Not saved. The page’s footer says why.",
                ));
            }
        }
    }
    Some(
        dialog
            .on_escape(move |_, cx| {
                let _ = entity.update(cx, close);
            })
            .into_any_element(),
    )
}

/// Hand the draft back to be written: the dialog closes when it was written (or changed
/// nothing), and stays open with why when it was refused.
fn save(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let Some(open) = root.pages.screen.settings.take() else {
        return;
    };
    let Ok(kind) = open.draft.draft().kind() else {
        root.pages.screen.settings = Some(open);
        return;
    };
    if let Err(refused) = root.app.screen.save_settings(open.draft, kind) {
        let (draft, refused) = *refused;
        root.pages.screen.settings = Some(Open {
            title: open.title,
            draft,
            refused: Some(refused),
        });
    }
    cx.notify();
}

fn close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    root.pages.screen.settings = None;
    cx.notify();
}
