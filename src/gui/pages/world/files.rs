//! Row commands own the file they were offered for, including when a menu
//! survives a reload. The rename field belongs to the local draft.
use super::{SplatRoot, on_key, on_words};
use crate::gui::pages::canvas;
use crate::{gui::kit, lookup::ContentIndex, world::files::Note};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window};

struct Command {
    action: kit::RowAction,
    label: &'static str,
    reason: Option<&'static str>,
    note: Note,
    campaign: uuid::Uuid,
}

impl Command {
    fn press(&self, root: &mut SplatRoot) {
        if self.reason.is_some() || root.app.campaigns.active_id() != Some(self.campaign) {
            return;
        }
        let page = &mut root.app.world_page;
        page.press_note(self.note.id);
        if self.action == kit::RowAction::Rename {
            page.files
                .rename(self.note.clone(), root.app.world_notes.texts());
            root.pages.world.focus_rename = true;
        } else if let Some(index) = root.app.lookup.index() {
            page.files.delete(self.note.clone(), index, &root.ctx);
        }
    }
}

/// Both the title and the list operate on the same revision and draft guards.
fn choices(root: &SplatRoot, id: uuid::Uuid) -> Option<[Command; 2]> {
    let (campaign, index) = super::world(root)?;
    let note = Note::of(&index, id)?;
    let page = &root.app.world_page;
    let reason = (page.files.checking() || page.creations.checking())
        .then_some("Wait until the file check ends.")
        .or_else(|| {
            root.app
                .world_note_unsaved(id)
                .then_some("Save or discard the unsaved changes first.")
        });
    Some([
        Command {
            action: kit::RowAction::Rename,
            label: "Rename…",
            reason,
            note: note.clone(),
            campaign: campaign.id,
        },
        Command {
            action: kit::RowAction::Delete,
            label: "Delete note",
            reason: reason.or_else(|| {
                page.has_name_draft(id)
                    .then_some("Finish or discard the name in Rename first.")
            }),
            note,
            campaign: campaign.id,
        },
    ])
}

pub(super) fn commands(
    root: &SplatRoot,
    id: uuid::Uuid,
    rows: &mut Vec<kit::RowCommand<SplatRoot>>,
) {
    if let Some(commands) = choices(root, id) {
        let add = canvas::Add::new(root, commands[0].campaign, &commands[0].note);
        let choose = add.clone();
        rows.push(kit::RowCommand::menu(
            format!("Add to canvas · {}", add.destination()),
            move |root, _, cx| {
                add.press(root);
                cx.notify();
            },
        ));
        if choose.can_choose() {
            rows.push(kit::RowCommand::menu(
                "Choose canvas…",
                move |root, _, cx| {
                    choose.choose(root);
                    cx.notify();
                },
            ));
        }
        rows.extend(commands.into_iter().map(|command| {
            let reason = command.reason;
            kit::RowCommand::keyed(command.action, command.label, move |root, _, cx| {
                command.press(root);
                cx.notify();
            })
            .blocked(reason)
        }));
    }
}

pub(super) fn title_menu(
    root: &SplatRoot,
    id: uuid::Uuid,
    files: Option<[kit::MenuItem; 2]>,
    cx: &Context<SplatRoot>,
) -> Option<AnyElement> {
    let commands = choices(root, id)?;
    let add = canvas::Add::new(root, commands[0].campaign, &commands[0].note);
    let choose = add.clone();
    let mut menu = kit::MenuButton::more(
        ("world-file-menu", id.as_u128() as u64),
        "world-file-more",
        &commands[0].note.name,
    )
    .item(
        kit::MenuItem::new("Copy link").on_click(cx.listener(move |root, _, window, cx| {
            super::list::copy_title(root, id, window, cx);
        })),
    )
    .item(
        kit::MenuItem::new("Open in Lookup").on_click(kit::clicked(cx, move |root| {
            root.app.open_in_lookup(id);
        })),
    )
    .item(
        kit::MenuItem::new("Add to canvas")
            .detail(add.destination().to_owned())
            .on_click(kit::clicked(cx, move |root| add.press(root))),
    );
    if choose.can_choose() {
        menu = menu.item(
            kit::MenuItem::new("Choose canvas…")
                .on_click(kit::clicked(cx, move |root| choose.choose(root))),
        );
    }
    if let Some([edit, show]) = files {
        menu = menu.item(edit).item(show);
    }
    for command in commands {
        let mut item = kit::MenuItem::new(command.label).blocked(command.reason);
        if command.action == kit::RowAction::Delete {
            item = item.removal();
        }
        menu = menu.item(item.on_click(kit::clicked(cx, move |root| command.press(root))));
    }
    Some(menu.into_any_element())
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
    let files = &root.app.world_page.files;
    let form = files.form()?;
    let checking = files.checking().then_some("Checking notes for links.");
    let error = files.error(root.app.campaigns.active_id()?);
    let focus = std::mem::take(&mut root.pages.world.focus_rename);
    let status = form.path(index);
    let field = kit::TextField::new("world-rename-name", form.words.clone())
        .name("New name")
        .focus_selected(focus)
        .disabled(checking.is_some())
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
        .child(match (checking, error, &status) {
            (Some(reason), _, _) => kit::secondary_text(reason).into_any_element(),
            (_, Some(reason), _) => kit::Message::new(kit::Tone::Error, reason.to_owned())
                .small()
                .into_any_element(),
            (_, _, Ok(path)) => kit::body_text(format!(
                "Splat will move the note to {path} and update links to it."
            ))
            .into_any_element(),
            (_, _, Err(reason)) => kit::body_text(reason.clone()).into_any_element(),
        })
        .action(
            kit::Button::secondary(
                "world-rename-close",
                if form.changed() {
                    "Keep draft"
                } else {
                    "Cancel"
                },
            )
            .blocked(checking)
            .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                root.app.world_page.files.close(false)
            })),
        );
    if form.changed() {
        let expected = form.words.clone();
        let id = form.note.id;
        dialog = dialog.action(
            kit::Button::quiet("world-rename-discard", "Discard draft")
                .blocked(checking)
                .on_click(kit::clicked(cx, move |root| {
                    let files = &mut root.app.world_page.files;
                    if files
                        .form()
                        .is_some_and(|form| form.note.id == id && form.words == expected)
                    {
                        files.close(true);
                    }
                })),
        );
    }
    Some(
        dialog
            .action(
                kit::Button::secondary("world-rename-alias", "Rename and keep alias")
                    .hint("Keep the old name as an alias for this note.")
                    .blocked(checking.map(str::to_owned).or_else(|| status.clone().err()))
                    .on_click(kit::clicked(cx, |root: &mut SplatRoot| {
                        if let Some(index) = root.app.lookup.index() {
                            root.app.world_page.files.submit_rename(
                                index,
                                &root.ctx,
                                crate::world::files::OldName::KeepAlias,
                            );
                        }
                    })),
            )
            .action(
                kit::Button::primary("world-rename-save", "Rename")
                    .blocked(checking.map(str::to_owned).or_else(|| status.err()))
                    .on_click(kit::clicked(cx, submit)),
            )
            .on_escape(on_key(cx, |root, _, _, _, _| {
                root.app.world_page.files.close(false)
            }))
            .present(window, cx),
    )
}
