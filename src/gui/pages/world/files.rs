//! Rename and delete, in the menu of a row and of the title, and the rename dialog. The Library uses
//! the dialog for the entries of the campaign.
use super::{SplatRoot, footer::protect, on_key, reader::Host};
use crate::gui::{kit::key_list::Place as Order, pages::canvas};
use crate::lookup::{ContentIndex, Item};
use crate::world::files::{Note, Rename};
use crate::{gui::kit, persistence::Campaign};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, prelude::FluentBuilder};

/// Words that wait for the DM. Text that saves itself in a moment is saved by the command.
const UNSAVED: &str = "Save or discard the unsaved changes first.";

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
        let id = self.note.id;
        root.app.world_page.press_note(id);
        let mut note = self.note.clone();
        if root.app.world_note_unsaved(id) {
            let saved = root.app.world_page.files.saved(id);
            let saved = saved.and_then(|note| match root.app.world_note_unsaved(id) {
                true => Err(UNSAVED.into()),
                false => Ok(note),
            });
            match saved {
                Ok(saved) => note = saved,
                Err(why) => return root.app.world_page.acts.refuse(why),
            }
        }
        if self.action == kit::RowAction::Rename {
            ask_name(root, note);
        } else if let Some(plan) = root.app.world_page.files.deletion(&note) {
            root.delete_note(plan, move |root, plan| {
                protect(root);
                root.app.world_page.files.delete_with(&note, plan, false);
            });
        }
    }
}

/// Ask for the new name of the note.
pub(crate) fn ask_name(root: &mut SplatRoot, note: Note) {
    let Some(index) = root.app.lookup.index() else {
        return;
    };
    let files = &mut root.app.world_page.files;
    (files.rename, files.error) = (Some(Rename::new(note, &index)), None);
    root.pages.world.focus_rename = true;
}

fn choices(root: &SplatRoot, id: uuid::Uuid) -> Option<[Command; 2]> {
    let (campaign, index) = super::world(root)?;
    let note = Note::of(&index, id)?;
    let reason = root.app.world_note_marked(id).then_some(UNSAVED);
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

/// F2 on the page: the open note, or why it waits.
pub(crate) fn rename(root: &mut SplatRoot) -> bool {
    let canvas = root.app.world_page.at.view == crate::world::page::View::Canvases;
    let open = super::reading(root).filter(|_| !canvas);
    let choices = open.and_then(|id| choices(root, id));
    let Some([command, _]) = choices else {
        return false;
    };
    match command.reason {
        Some(why) => root.app.world_page.acts.refuse(why),
        None => command.press(root),
    }
    true
}

pub(super) fn commands(
    root: &SplatRoot,
    id: uuid::Uuid,
    rows: &mut Vec<kit::RowCommand<SplatRoot>>,
) {
    if let Some(commands) = choices(root, id) {
        let add = canvas::Add::new(root, commands[0].campaign, &commands[0].note);
        let choose = add.can_choose().then(|| add.clone());
        let destination = add.destination().to_owned();
        let add = kit::RowCommand::menu("Add to canvas", move |root, window, cx| {
            add.press(root, window, cx);
            cx.notify();
        });
        rows.push(add.detail(destination));
        rows.extend(choose.map(|add| {
            kit::RowCommand::menu("Choose canvas…", move |root, _, cx| {
                add.choose(root);
                cx.notify();
            })
        }));
        if let Some(campaign) = root.app.campaigns.active_campaign() {
            rows.extend(kit::OpenFile::commands(
                campaign.path.join(&commands[0].note.path),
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

/// The acts on the file of the shown note, in the order of a row menu. A note that has a second copy
/// has only its file here.
pub(super) fn title_menu(
    root: &SplatRoot,
    host: Host,
    item: &Item,
    campaign: &Campaign,
    first: Vec<(Order, kit::MenuItem)>,
    trigger: &gpui::FocusHandle,
    cx: &Context<SplatRoot>,
) -> Option<kit::MenuButton> {
    let id = item.entry.id;
    let own = item.is_private() && (item.entry.kind == "world" || item.is_world_note());
    if !own && first.is_empty() {
        return None;
    }
    let commands = match host {
        Host::World => choices(root, id),
        Host::Lookup => None,
    };
    let mut items = first;
    let choice = |label, press: Box<dyn Fn(&mut SplatRoot)>| {
        kit::MenuItem::new(label).on_click(kit::clicked(cx, press))
    };
    let add_item = |add: canvas::Add| {
        let destination = add.destination().to_owned();
        let press = cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            add.press(root, window, cx);
            cx.notify();
        });
        let add = kit::MenuItem::new("Add to canvas").on_click(press);
        (Order::Own, add.detail(destination))
    };
    if own
        && host == Host::Lookup
        && let Some(note) = root
            .app
            .lookup
            .index()
            .and_then(|index| Note::of(&index, id))
    {
        items.push(add_item(canvas::Add::new(root, campaign.id, &note)));
    }
    if own && let Some([command, _]) = &commands {
        let add = canvas::Add::new(root, command.campaign, &command.note);
        let copy = cx.listener(move |root, _, window, cx| {
            super::list::copy_title(root, id, window, cx);
        });
        let open = Box::new(move |root: &mut SplatRoot| root.app.open_in_lookup(id));
        let choose = add.can_choose().then(|| add.clone());
        let index = root.app.lookup.index();
        if index.is_some_and(|index| crate::world::edit::editable(item, &index)) {
            let go = super::list::move_to(id);
            let go =
                cx.listener(move |root, _: &gpui::ClickEvent, window, cx| go(root, window, cx));
            let go = kit::MenuItem::new("Move to…").on_click(go);
            let reason = crate::world::unread(&item.entry, "in");
            items.push((Order::Own, go.blocked(reason)));
        }
        items.push(add_item(add));
        if let Some(add) = choose {
            let choose = choice("Choose canvas…", Box::new(move |root| add.choose(root)));
            items.push((Order::Own, choose));
        }
        items.push((Order::Lookup, choice("Open in Lookup", open)));
        items.push((Order::Link, kit::MenuItem::new("Copy link").on_click(copy)));
    }
    if own {
        let path = campaign.path.join(&item.entry.path);
        let edit = kit::OpenFile::Edit(path.clone()).menu_item();
        items.push((Order::File, edit.detail(item.entry.path.clone())));
        let show = kit::OpenFile::Show(path.clone()).menu_item();
        items.push((Order::File, show));
        let earlier = kit::OpenFile::Earlier(path).menu_item();
        items.push((Order::File, earlier));
    }
    for command in commands.into_iter().flatten().filter(|_| own) {
        let (label, reason) = (command.label, command.reason);
        let removal = command.action == kit::RowAction::Delete;
        let item = choice(label, Box::new(move |root| command.press(root))).blocked(reason);
        // The Delete key is for a row of the list only.
        items.push(match removal {
            true => (Order::Delete, item.removal()),
            false => (Order::Rename, item.key("F2")),
        });
    }
    let menu = host.id(("world-file-menu", id.as_u128() as u64));
    let more = kit::IconButton::more(host.id("world-file-more"), &item.entry.name);
    let menu = kit::MenuButton::new(menu, more.track(trigger));
    let items = kit::key_list::in_order(items);
    Some(items.into_iter().fold(menu, kit::MenuButton::item))
}

fn submit(root: &mut SplatRoot, keep_alias: bool) {
    protect(root);
    root.app.world_page.files.submit_rename(keep_alias);
}

fn close(root: &mut SplatRoot) {
    root.app.world_page.files.rename = None;
}

pub(crate) fn dialog(
    root: &mut SplatRoot,
    index: &ContentIndex,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let files = &root.app.world_page.files;
    let form = files.rename.as_ref()?;
    let focus = std::mem::take(&mut root.pages.world.focus_rename);
    let (status, keeps_name) = (form.path(index), form.keeps_name());
    let field = kit::TextField::new("world-rename-name", form.words.clone())
        .name("New name")
        .focus_selected(focus)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            let files = &mut root.app.world_page.files;
            files.error = None;
            if let Some(form) = &mut files.rename {
                words.clone_into(&mut form.words);
            }
        }))
        .on_enter(on_key(cx, move |root, _, _, _, _| submit(root, keeps_name)));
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
    let unlinked = keeps_name.then(|| {
        let (use_it, them) = match form.unlinked {
            1 => ("1 note uses".to_owned(), "it"),
            count => (format!("{count} notes use"), "them"),
        };
        let old = &form.note.name;
        let words = format!("{use_it} “{old}” without a link. An alias keeps {them} connected.");
        kit::body_text(words)
    });
    let blocked = status.err();
    let act = |keep_alias: bool| {
        let (id, label) = match keep_alias {
            true => ("world-rename-alias", "Rename and keep alias"),
            false => ("world-rename-save", "Rename"),
        };
        let button = match keep_alias == keeps_name {
            true => kit::Button::primary(id, label),
            false => kit::Button::secondary(id, label),
        };
        button
            .when(keep_alias, |button| {
                button.hint("Keep the old name as an alias for this note.")
            })
            .blocked(blocked.clone())
            .on_click(kit::clicked(cx, move |root| submit(root, keep_alias)))
    };
    let dialog = kit::Dialog::new("world-rename", format!("Rename “{}”", form.note.name))
        .child(kit::secondary_text(form.note.path.clone()))
        .child(kit::field("New name", None, None, field))
        .child(result)
        .children(unlinked)
        .action(
            kit::Button::secondary("world-rename-close", "Cancel")
                .on_click(kit::clicked(cx, close)),
        )
        .action(act(!keeps_name))
        .action(act(keeps_name))
        .on_escape(on_key(cx, |root, _, _, _, _| close(root)));
    Some(dialog.present(window, cx))
}
