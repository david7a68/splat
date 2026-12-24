//! The dialog that copies an entry to a campaign or a package.
use crate::content_workspace::CopyPlan;
use crate::copy_dialog::{CopyDialog, CopyDrafts, Destination, destinations};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{Type, TypeFace as _, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::FluentBuilder as _,
};
use uuid::Uuid;

fn close(root: &mut SplatRoot) {
    root.app.close_copy_dialog();
}

/// Change the open dialog.
fn act(root: &mut SplatRoot, act: impl FnOnce(&mut CopyDialog, &mut SplatRoot)) {
    if let Some(mut dialog) = root.app.copy_dialog.take() {
        act(&mut dialog, root);
        root.app.copy_dialog = Some(dialog);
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
    .letters()
    .on_select(kit::on_edit(cx, |root, key: &(bool, Uuid)| {
        act(root, |dialog, _| {
            dialog.edit(|dialog| dialog.destination = Some(*key));
        });
    }));
    // The first empty field has the keyboard.
    let focus = std::mem::take(&mut dialog.focus_name);
    let choose = choose.focus(focus && dialog.destination.is_none());
    let create = |root: &mut SplatRoot| root.app.make_copy();
    let set_name = |dialog: &mut CopyDialog, words: &str| words.clone_into(&mut dialog.name);
    let name = field("copy-name", dialog.name.clone(), "Copy name", set_name, cx)
        .focus_selected(focus && dialog.destination.is_some())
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
    // One button, so the keyboard stays on it.
    let clear = |label: &str, press: fn(&mut CopyDrafts, &mut CopyDialog)| {
        kit::Button::quiet("copy-clear", label.to_owned()).on_click(kit::clicked(cx, move |root| {
            act(root, |dialog, root| {
                press(&mut root.app.copy_drafts, dialog)
            });
        }))
    };
    if dialog.changed() {
        frame = frame.lead(clear("Clear changes", CopyDrafts::discard));
    } else if root.app.copy_drafts.can_undo_discard(dialog) {
        frame = frame.lead(clear("Undo clear", CopyDrafts::undo_discard));
    }
    let cancel = kit::Button::quiet("copy-cancel", "Cancel").on_click(kit::clicked(cx, close));
    // A name that the DM types moves nothing.
    let warning = kit::v_flex().min_h(Type::Small.line_px() * 2.);
    frame = frame.child(warning.children(dialog.same_name_warning().map(kit::help)));
    let planned = dialog.plan().zip(to);
    let why = planned.is_none();
    let why = why.then(|| dialog.error().or(waits).unwrap_or("Review the copy first."));
    let why = why.map(str::to_owned);
    // The last plan keeps its room under the words that say why the copy waits, and the button keeps
    // its label, so the buttons stay in place.
    let last = dialog.last_plan().zip(to);
    let slot = || kit::v_flex().gap(XS).col_start(1).row_start(1);
    let shown = last.map(|(plan, to)| {
        let lines = slot().children(files(dialog, plan, to));
        lines.when(planned.is_none(), Styled::invisible)
    });
    let instead = match dialog.error() {
        _ if planned.is_some() => None,
        Some(error) => {
            let again = kit::clicked(cx, |root| {
                act(root, |dialog, root| {
                    dialog.retry(&root.app.campaigns, &root.ctx)
                });
            });
            let again = kit::Button::secondary("copy-retry", "Try again").on_click(again);
            let failure = kit::Message::new(kit::Tone::Error, error.to_owned());
            Some(slot().pt(XS).child(failure.action(again)))
        }
        None => Some(slot().children(why.clone().map(kit::secondary_text))),
    };
    let lines = div().grid().grid_cols(1);
    let lines = lines.min_h(Type::Small.line_px() * 2. + XS);
    let lines = lines.children(shown).children(instead);
    let label = match last.map_or(0, |(plan, _)| plan.shared.len()) {
        0 => "Copy".to_owned(),
        more => format!("Copy {} entries", more + 1),
    };
    let commit = kit::Button::primary("copy-create", label)
        .blocked(why.clone())
        .on_click(kit::clicked(cx, create));
    frame
        .child(kit::rule())
        .child(lines)
        .child(texts(dialog, why, cx))
        .action(cancel)
        .action(commit)
}

/// The files that the copy writes, and the entries that must be there.
fn files(dialog: &CopyDialog, plan: &CopyPlan, to: &Destination) -> Vec<AnyElement> {
    let path = |relative: &str| kit::secondary_text(format!("Will create {}/{relative}", to.label));
    let full = plan.root.join(&plan.relative);
    let own = div()
        .id("copy-path")
        .with_tooltip(format!("Will create {}", full.display()))
        .child(path(&plan.relative));
    let mut lines = vec![own.into_any_element()];
    for shared in &plan.shared {
        let because = match plan.shared.len() {
            1 => format!("{} links to it", dialog.source.entry.name),
            _ => "a copied entry links to it".to_owned(),
        };
        let words = format!("Also copies {}, because {because}.", shared.name);
        lines.push(kit::secondary_text(words).into_any_element());
        lines.push(path(&shared.relative).into_any_element());
    }
    let needed = &plan.dependencies;
    if needed.is_empty() {
        lines.push(kit::secondary_text("Copies no other entry.").into_any_element());
    } else if (needed.iter()).any(|name| plan.shared.iter().all(|file| file.name != *name)) {
        let title = format!("Required entries: {}", needed.len());
        lines.push(kit::group_heading(&title, 0, false).into_any_element());
        let names = needed.iter().map(|name| kit::body_text(name.clone()));
        lines.extend(names.map(IntoElement::into_any_element));
    }
    lines
}

/// The words of each file, when the DM asks for them. They keep their room while the copy waits.
fn texts(
    dialog: &CopyDialog,
    waits: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let mono = |text: &str| kit::text(Type::Mono, colors().text, text.to_owned());
    let plan = dialog.last_plan().filter(|_| dialog.review_files);
    let body = kit::v_flex().gap(XS);
    let body = body.when(waits.is_some(), Styled::invisible);
    let section = kit::Section::new("copy-files", "Review files and fields", plan.is_some())
        .blocked(waits)
        .on_toggle(kit::on_edit(cx, |root, show: &bool| {
            act(root, |dialog, _| dialog.review_files = *show);
        }));
    let files = plan.into_iter().flat_map(|plan| {
        let shared = plan.shared.iter().map(|file| (&file.relative, &file.text));
        std::iter::once((&plan.relative, &plan.text)).chain(shared)
    });
    section.child(files.fold(body, |body, (path, text)| {
        body.child(kit::group_heading(path, 0, false))
            .child(mono(text))
    }))
}
