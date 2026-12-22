//! Rename and delete, in the menu of a row and of the title, and the rename dialog.
use super::{SplatRoot, footer::protect, on_key, on_words};
use crate::gui::pages::canvas;
use crate::world::files::{Note, Rename};
use crate::{gui::kit, lookup::ContentIndex};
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
        root.app.world_page.press_note(self.note.id);
        if self.action == kit::RowAction::Rename {
            root.app.world_page.files.rename = Some(Rename {
                note: self.note.clone(),
                words: self.note.name.clone(),
            });
            root.pages.world.focus_rename = true;
        } else {
            protect(root, Some(self.note.id));
            root.app.world_page.files.delete(&self.note);
        }
    }
}

fn choices(root: &SplatRoot, id: uuid::Uuid) -> Option<[Command; 2]> {
    let (campaign, index) = super::world(root)?;
    let note = Note::of(&index, id)?;
    let reason = root
        .app
        .world_note_unsaved(id)
        .then_some("Save or discard the unsaved changes first.");
    let command = |action, label| Command {
        action,
        label,
        reason,
        note: note.clone(),
        campaign: campaign.id,
    };
    Some([
        command(kit::RowAction::Rename, "Rename…"),
        command(kit::RowAction::Delete, "Delete note"),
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

fn submit(root: &mut SplatRoot, keep_alias: bool) {
    protect(root, None);
    root.app.world_page.files.submit_rename(keep_alias);
}

fn close(root: &mut SplatRoot) {
    root.app.world_page.files.rename = None;
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let files = &root.app.world_page.files;
    let form = files.rename.as_ref()?;
    let focus = std::mem::take(&mut root.pages.world.focus_rename);
    let status = form.path(index);
    let field = kit::TextField::new("world-rename-name", form.words.clone())
        .name("New name")
        .focus_selected(focus)
        .on_change(on_words(cx, |root, words| {
            let files = &mut root.app.world_page.files;
            files.error = None;
            if let Some(form) = &mut files.rename {
                words.clone_into(&mut form.words);
            }
        }))
        .on_enter(on_key(cx, |root, _, _, _, _| submit(root, false)))
        .on_escape(on_key(cx, |root, _, _, _, _| close(root)));
    let result = match (&files.error, &status) {
        (Some(reason), _) => kit::Message::new(kit::Tone::Error, reason.clone())
            .small()
            .into_any_element(),
        (_, Ok(path)) => {
            let words = format!("Splat will move the note to {path} and update links to it.");
            kit::body_text(words).into_any_element()
        }
        (_, Err(reason)) => kit::body_text(reason.clone()).into_any_element(),
    };
    let blocked = status.err();
    let dialog = kit::Dialog::new("world-rename", format!("Rename “{}”", form.note.name))
        .child(kit::secondary_text(form.note.path.clone()))
        .child(kit::field("New name", None, None, field))
        .child(result)
        .action(
            kit::Button::secondary("world-rename-close", "Cancel")
                .on_click(kit::clicked(cx, close)),
        )
        .action(
            kit::Button::secondary("world-rename-alias", "Rename and keep alias")
                .hint("Keep the old name as an alias for this note.")
                .blocked(blocked.clone())
                .on_click(kit::clicked(cx, |root| submit(root, true))),
        )
        .action(
            kit::Button::primary("world-rename-save", "Rename")
                .blocked(blocked)
                .on_click(kit::clicked(cx, |root| submit(root, false))),
        )
        .on_escape(on_key(cx, |root, _, _, _, _| close(root)));
    Some(dialog.present(window, cx))
}
