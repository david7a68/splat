//! The dialog that copies an entry to a campaign or a package.
use crate::content_workspace::CopyPlan;
use crate::copy_dialog::{CopyDialog, Destination, destinations};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div,
};
use uuid::Uuid;

fn close(root: &mut SplatRoot) {
    root.app.follow_copy_dialog(false);
}

/// Change the open dialog, then do what it asks of the app.
fn act(root: &mut SplatRoot, act: impl FnOnce(&mut CopyDialog, &mut SplatRoot)) {
    if let Some(mut dialog) = root.app.copy_dialog.take() {
        act(&mut dialog, root);
        root.app.copy_dialog = Some(dialog);
        root.app.follow_copy_dialog(true);
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(mut dialog) = root.app.copy_dialog.take() else {
        return div().into_any_element();
    };
    let title = format!("Copy “{}” to…", dialog.source.entry.name);
    let frame = kit::Dialog::new("copy-entry", title).on_escape(kit::on_act(cx, close));
    let frame = review(root, &mut dialog, frame, window, cx);
    root.app.copy_dialog = Some(dialog);
    frame.present(window, cx)
}

fn field(
    id: &'static str,
    value: String,
    name: &'static str,
    set: impl Fn(&mut CopyDialog, &str) + 'static,
    cx: &mut Context<SplatRoot>,
) -> kit::TextField {
    kit::TextField::new(id, value)
        .name(name)
        .on_change(kit::on_edit(cx, move |root, words: &str| {
            act(root, |dialog, _| dialog.edit(|dialog| set(dialog, words)));
        }))
}

/// The questions of a copy, and the review of what it writes.
fn review(
    root: &mut SplatRoot,
    dialog: &mut CopyDialog,
    mut frame: kit::Dialog,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> kit::Dialog {
    let places = destinations(&root.app.campaigns);
    let waits = dialog.prepare(&places);
    let to = dialog.selected(&places);
    let choices = places.iter().map(|place| (place.key(), place.words()));
    let choose = kit::Dropdown::keyed(
        "copy-destination",
        "Destination",
        choices,
        dialog.destination,
    )
    .on_select(kit::on_edit(cx, |root, key: &(bool, Uuid)| {
        act(root, |dialog, _| {
            dialog.edit(|dialog| dialog.destination = Some(*key));
        });
    }));
    let create = |root: &mut SplatRoot| {
        act(root, |dialog, root| dialog.create(&root.app.campaigns));
    };
    let set_name = |dialog: &mut CopyDialog, words: &str| words.clone_into(&mut dialog.name);
    let name = field("copy-name", dialog.name.clone(), "Copy name", set_name, cx)
        .focus_selected(std::mem::take(&mut dialog.focus_name))
        .on_enter(kit::on_act(cx, create));
    frame = frame
        .child(kit::body_text("This makes a separate copy you can change."))
        .child(kit::gap(XS))
        .child(kit::field("Destination", None, None, choose))
        .child(kit::field("Copy name", None, None, name));
    if let Some(to) = to {
        let folder = super::forms::folder_combo(
            root,
            "copy-folder",
            &dialog.folder,
            crate::library::copy_folder(&dialog.source.entry),
            Some(to.path.clone()),
            |root, words| {
                act(root, |dialog, _| {
                    dialog.edit(|dialog| words.clone_into(&mut dialog.folder));
                });
            },
            window,
            cx,
        );
        let help = SharedString::new_static(super::forms::FOLDER_HELP);
        frame = frame.child(kit::field("Folder", Some(help), None, folder));
        if dialog.whole(to) {
            frame = frame.child(kit::help(
                "The campaign already includes every entry in this package.",
            ));
        } else if !to.campaign && root.app.campaigns.active_id().is_some() {
            let toggle = kit::clicked(cx, |root| {
                act(root, |dialog, _| {
                    dialog.edit(|dialog| dialog.not_used = !dialog.not_used);
                });
            });
            let used =
                kit::Checkbox::new("copy-used", "Choose for this campaign", !dialog.not_used)
                    .on_click(toggle);
            let help = kit::help("Adds the copy to this campaign’s package choices.");
            frame = frame.child(kit::v_flex().gap(XS).child(used).child(help));
        }
    }
    if root.app.copy_drafts.can_undo_discard(dialog) {
        let undo = kit::clicked(cx, |root| {
            act(root, |dialog, root| {
                root.app.copy_drafts.undo_discard(dialog)
            });
        });
        let undo = kit::Button::quiet("copy-undo-clear", "Undo clear").on_click(undo);
        let words = "Cleared your changes.";
        frame = frame.child(kit::Message::new(kit::Tone::Success, words).action(undo));
    }
    if dialog.changed() {
        let clear = kit::clicked(cx, |root| {
            act(root, |dialog, root| root.app.copy_drafts.discard(dialog));
        });
        frame = frame.lead(kit::Button::quiet("copy-clear", "Clear changes").on_click(clear));
    }
    let cancel = kit::Button::quiet("copy-cancel", "Cancel").on_click(kit::clicked(cx, close));
    frame = frame.children(dialog.same_name_warning().map(kit::help));
    let commit = |label: String, why: Option<String>| {
        kit::Button::primary("copy-create", label)
            .blocked(why)
            .on_click(kit::clicked(cx, create))
    };
    if let Some((plan, to)) = dialog.plan().zip(to) {
        let label = match plan.shared.len() {
            0 => "Copy".to_owned(),
            more => format!("Copy {} entries", more + 1),
        };
        let why = dialog.choice_block(to, &root.app.campaigns);
        let commit = commit(label, why.map(str::to_owned));
        return files(dialog, plan, to, frame, cx)
            .children(why.map(kit::help))
            .action(cancel)
            .action(commit);
    }
    let reason = waits.unwrap_or("Review the copy first.");
    let commit = commit("Copy".into(), Some(dialog.error().unwrap_or(reason).into()));
    frame = match dialog.error() {
        None => frame.child(kit::secondary_text(reason)),
        Some(error) => {
            let again = kit::clicked(cx, |root| {
                act(root, |dialog, root| {
                    dialog.retry(&root.app.campaigns, &root.ctx)
                });
            });
            let again = kit::Button::secondary("copy-retry", "Try again").on_click(again);
            let failure = kit::Message::new(kit::Tone::Error, error.to_owned());
            frame.child(failure.action(again))
        }
    };
    frame.action(cancel).action(commit)
}

/// The files that the copy writes, and the entries that must be there.
fn files(
    dialog: &CopyDialog,
    plan: &CopyPlan,
    to: &Destination,
    mut frame: kit::Dialog,
    cx: &mut Context<SplatRoot>,
) -> kit::Dialog {
    let c = colors();
    let path = |relative: &str| kit::secondary_text(format!("Will create {}/{relative}", to.label));
    let full = plan.root.join(&plan.relative);
    frame = frame.child(kit::rule()).child(
        div()
            .id("copy-path")
            .with_tooltip(format!("Will create {}", full.display()))
            .child(path(&plan.relative)),
    );
    for shared in &plan.shared {
        let because = match plan.shared.len() {
            1 => format!("{} links to it", dialog.source.entry.name),
            _ => "a copied entry links to it".to_owned(),
        };
        let words = format!("Also copies {}, because {because}.", shared.name);
        frame = frame
            .child(kit::secondary_text(words))
            .child(path(&shared.relative));
    }
    let needed = &plan.dependencies;
    if needed.is_empty() {
        frame = frame.child(kit::secondary_text("Copies no other entry."));
    } else if (needed.iter()).any(|name| plan.shared.iter().all(|file| file.name != *name)) {
        let title = format!("Required entries: {}", needed.len());
        frame = frame
            .child(kit::group_heading(&title, 0, false))
            .children(needed.iter().map(|name| kit::body_text(name.clone())));
    }
    let open = dialog.review_files;
    let mono = |text: &str| kit::text(Type::Mono, c.text, text.to_owned());
    let mut section = kit::Section::new("copy-files", "Review files and fields", open).on_toggle(
        kit::on_edit(cx, |root, show: &bool| {
            act(root, |dialog, _| dialog.review_files = *show);
        }),
    );
    if open {
        let shared = plan.shared.iter().map(|file| (&file.relative, &file.text));
        for (path, text) in std::iter::once((&plan.relative, &plan.text)).chain(shared) {
            section = section
                .child(kit::group_heading(path, 0, false))
                .child(mono(text));
        }
    }
    frame.child(section)
}
