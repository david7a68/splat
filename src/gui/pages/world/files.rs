//! Row commands own the file they were offered for, including when a menu
//! survives a reload. The rename field belongs to the local draft.
use super::{SplatRoot, on_key, on_words};
use crate::{gui::kit, lookup::ContentIndex, world::files::Note};
use gpui::{AnyElement, Context, ParentElement, Styled, Window};

pub(super) fn commands(
    root: &SplatRoot,
    id: uuid::Uuid,
    rows: &mut Vec<kit::RowCommand<SplatRoot>>,
) {
    let Some((campaign, index)) = super::world(root) else {
        return;
    };
    let Some(note) = Note::of(&index, id) else {
        return;
    };
    let rename = note.clone();
    let page = &root.app.world_page;
    let busy = (page.files.checking() || page.creations.checking())
        .then_some("Wait until the file check ends.");
    let reason = busy.or_else(|| {
        root.app
            .world_note_unsaved(id)
            .then_some("Save or discard the unsaved changes first.")
    });
    let owner = campaign.id;
    rows.push(
        kit::RowCommand::keyed(
            kit::RowAction::Rename,
            "Rename…",
            move |root: &mut SplatRoot, _, cx| {
                if root.app.campaigns.active_id() == Some(owner) {
                    let page = &mut root.app.world_page;
                    page.press_note(id);
                    page.files.rename(rename.clone(), page.reader.texts());
                    root.pages.world.focus_rename = true;
                    cx.notify();
                }
            },
        )
        .blocked(reason),
    );
    rows.push(
        kit::RowCommand::keyed(
            kit::RowAction::Delete,
            "Delete note",
            move |root: &mut SplatRoot, _, cx| {
                if root.app.campaigns.active_id() == Some(owner)
                    && let Some(index) = root.app.lookup.index()
                {
                    let page = &mut root.app.world_page;
                    page.press_note(id);
                    page.files.delete(note.clone(), index, &root.ctx);
                    cx.notify();
                }
            },
        )
        .blocked(reason),
    );
}

fn submit(root: &mut SplatRoot) {
    if let Some(index) = root.app.lookup.index() {
        root.app.world_page.files.submit(index, &root.ctx);
    }
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let form = root.app.world_page.files.form()?;
    let focus = std::mem::take(&mut root.pages.world.focus_rename);
    let status = form.path(index);
    let field = kit::TextField::new("world-rename-name", form.words.clone())
        .name("New name")
        .focus_selected(focus)
        .on_change(on_words(cx, |root, words| {
            root.app.world_page.files.type_name(words)
        }))
        .on_enter(on_key(cx, |root, _, _, _, _| submit(root)))
        .on_escape(on_key(cx, |root, _, _, _, _| {
            root.app.world_page.files.close(false)
        }));
    let mut dialog = kit::Dialog::new("world-rename", format!("Rename “{}”", form.note.name))
        .child(kit::secondary_text(form.note.path.clone()))
        .child(kit::field("New name", None, None, field))
        .child(kit::body_text(match &status {
            Ok(path) => format!("Splat will move the note to {path} and update links to it."),
            Err(reason) => reason.clone(),
        }));
    if form.changed() {
        let expected = form.words.clone();
        let id = form.note.id;
        dialog = dialog.child(
            kit::h_flex()
                .pl(crate::gui::theme::S)
                .child(super::discard_menu(
                    "world-rename-discard-menu",
                    kit::Button::quiet("world-rename-discard", "Discard draft…").line_start(),
                    "Discard this name?",
                    "Discard rename",
                    cx,
                    move |root| {
                        let files = &mut root.app.world_page.files;
                        if files
                            .form()
                            .is_some_and(|form| form.note.id == id && form.words == expected)
                        {
                            files.close(true);
                        }
                    },
                )),
        );
    }
    Some(
        dialog
            .action(
                kit::Button::secondary(
                    "world-rename-close",
                    if form.changed() {
                        "Keep draft"
                    } else {
                        "Cancel"
                    },
                )
                .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                    root.app.world_page.files.close(false)
                })),
            )
            .action(
                kit::Button::primary("world-rename-save", "Rename")
                    .blocked(status.err())
                    .on_click(kit::clicked(cx, submit)),
            )
            .on_escape(on_key(cx, |root, _, _, _, _| {
                root.app.world_page.files.close(false)
            }))
            .present(window, cx),
    )
}
