//! A tile's settings: the contract's hook for a kind that has some (a section tile's note and
//! heading, a quick-action tile's actions). `Settings` in Arrange mode, or `Add tile` for a kind
//! with settings, opens a dialog with the kind's own form (`tiles::settings_form`), which edits
//! a draft the page keeps (`tiles::Draft`). `Save` writes the kind with its new settings
//! through the one write (`Arrange::Settings`), so the result and its Undo are the page's;
//! `Cancel` and Escape leave the file as it was. The form is small, so its words stay unsaved
//! until its own `Save` (AGENTS.md, Saved work stays saved).
use super::tiles;
use crate::gui::theme::{Type, colors};
use crate::gui::{SplatRoot, kit};
use crate::screen::{Arrange, Tile, TileKey};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, div};

/// A settings dialog that is open.
pub(crate) struct Open {
    key: TileKey,
    title: String,
    pub(super) draft: tiles::Draft,
}

/// Open the settings of `tile` (named by `key`): true when its kind has any.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Settings of Arrange mode and Add tile open it next"
    )
)]
pub(super) fn open(root: &mut SplatRoot, key: &TileKey, tile: &Tile) -> bool {
    let Some(draft) = tiles::Draft::of(&tile.kind) else {
        return false;
    };
    root.pages.screen.settings = Some(Open {
        key: key.clone(),
        title: tile.kind.title(),
        draft,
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
    let waits = open.draft.kind().err();
    let form = tiles::settings_form(root, window, cx)?;
    let entity = cx.entity().downgrade();
    let mut dialog = kit::Dialog::new("screen-settings", title)
        .child(form)
        .action(
            kit::Button::secondary("screen-settings-cancel", "Cancel")
                .on_click(cx.listener(|root, _, _, cx| close(root, cx))),
        )
        .action(
            kit::Button::primary("screen-settings-save", "Save")
                .blocked(waits)
                .on_click(cx.listener(|root, _, _, cx| save(root, cx))),
        )
        .on_escape(move |_, cx| {
            let _ = entity.update(cx, close);
        });
    if let Some(reason) = waits {
        dialog = dialog.child(div().child(kit::text(Type::Small, colors().muted, reason)));
    }
    Some(dialog.into_any_element())
}

/// Write the draft's settings; the dialog closes when they were written or are as they were.
fn save(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let Some(open) = &root.pages.screen.settings else {
        return;
    };
    let Ok(kind) = open.draft.kind() else {
        return;
    };
    let act = Arrange::Settings {
        grid: open.key.grid().clone(),
        tile: open.key.tile().clone(),
        kind,
    };
    match root.app.screen.arrange(act) {
        Ok(()) | Err(crate::screen::NotWritten::Refused(crate::screen::Why::NoChange)) => {
            close(root, cx);
        }
        // The page's footer says why (a change from outside, a failed write).
        Err(_) => close(root, cx),
    }
}

fn close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    root.pages.screen.settings = None;
    cx.notify();
}
