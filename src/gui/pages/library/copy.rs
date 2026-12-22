//! The dialog that copies an entry to a campaign or a package.
use crate::content_workspace::CopyPlan;
use crate::copy_dialog::{Copied, CopyDialog, Destination, destinations};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{HAIRLINE_WIDTH, S, Type, XS, colors};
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
    let title = match dialog.copied {
        Some(_) => "Copied".to_owned(),
        None => format!("Copy “{}” to…", dialog.source.entry.name),
    };
    let frame = kit::Dialog::new("copy-entry", title).on_escape(kit::on_act(cx, close));
    let frame = match &dialog.copied {
        Some(copied) => done(root, copied, frame, cx),
        None => review(root, &mut dialog, frame, window, cx),
    };
    root.app.copy_dialog = Some(dialog);
    frame.present(window, cx)
}

/// What the copy did, and where to go on.
fn done(
    root: &SplatRoot,
    copied: &Copied,
    mut frame: kit::Dialog,
    cx: &mut Context<SplatRoot>,
) -> kit::Dialog {
    let path = copied.path.display().to_string();
    let error = |words: String| kit::Message::new(kit::Tone::Error, words);
    frame = frame.child(div().id("copy-result").with_tooltip(path.clone()).child(
        kit::Message::new(kit::Tone::Success, copied.message.clone()),
    ));
    if let Some(why) = &copied.add_error {
        frame = frame.child(error(why.clone()));
    }
    if let Some(campaign) = &copied.other_campaign {
        frame = frame
            .child(kit::body_text(format!(
                "Open {campaign} to edit this copy."
            )))
            .child(kit::secondary_text(path));
    }
    if let Some(why) = &copied.choice_error {
        let again = kit::Button::secondary("copy-retry-choice", "Try again")
            .name("Try again to choose for this campaign")
            .on_click(kit::clicked(cx, |root| {
                act(root, |dialog, root| {
                    dialog.retry_choice(&root.app.campaigns)
                });
            }));
        let words = format!("Could not choose this copy for the campaign. {why}");
        frame = frame.child(error(words).action(again));
    }
    let another = kit::clicked(cx, |root| {
        act(root, |dialog, root| {
            dialog.copy_another(&root.app.campaigns, &root.ctx);
        });
    });
    frame = frame
        .action(kit::Button::quiet("copy-close", "Close").on_click(kit::clicked(cx, close)))
        .action(kit::Button::secondary("copy-another", "Copy again to…").on_click(another));
    let draft = root.app.encounters.library_destination();
    let draft = draft.filter(|_| copied.entry.kind == "creature" && copied.active.is_some());
    if copied.other_campaign.is_none() {
        let edit = kit::Button::primary_when(draft.is_none(), "copy-edit", "Edit the copy");
        frame = frame.action(edit.on_click(kit::clicked(cx, |root| {
            act(root, |dialog, _| {
                let copied = dialog.copied.as_ref();
                dialog.edit_copy = copied.map(|copied| copied.entry.clone());
            });
            close(root);
        })));
    }
    if let Some((key, name)) = draft {
        let add = kit::clicked(cx, move |root| {
            let app = &mut root.app;
            let creature = app
                .copy_dialog
                .as_mut()
                .and_then(|dialog| dialog.draft_creature(&app.campaigns));
            if let Some((id, name, place)) = creature
                && super::add_to_draft(root, key, id, &name, &place)
            {
                close(root);
            }
        });
        let add = kit::Button::primary("copy-add-to-draft", format!("Add to {name}")).on_click(add);
        frame = frame.action(add);
    }
    frame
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
    let waits = dialog.prepare(&places, &root.ctx);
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
            dialog.folder.to_lowercase(),
            Some((to.path.clone(), None)),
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
        let undo = kit::Button::quiet("copy-undo-discard", "Undo discard").on_click(undo);
        let words = crate::design::outcome::discarded_draft("Copy draft").to_string();
        frame = frame.child(kit::Message::new(kit::Tone::Success, words).action(undo));
    }
    let changed = dialog.changed();
    if changed {
        let discard = kit::clicked(cx, |root| {
            act(root, |dialog, root| root.app.copy_drafts.discard(dialog));
        });
        frame = frame
            .action(kit::Button::destructive("copy-discard", "Discard draft").on_click(discard));
    }
    let cancel = if changed { "Keep draft" } else { "Cancel" };
    let cancel = kit::Button::quiet("copy-cancel", cancel).on_click(kit::clicked(cx, close));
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
            let mut failure = kit::Message::new(kit::Tone::Error, error.to_owned());
            let folder = dialog.failed_folder();
            if let Some(url) = folder.and_then(crate::design::outcome::file_url) {
                let show = kit::link("copy-folder-link", "Show folder");
                failure = failure.action(show.on_click(move |_, _, cx| cx.open_url(&url)));
            }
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
    frame = frame.child(section);
    let body = crate::sessions::split_note(&plan.text).map_or("", |(_, body)| body.trim());
    if open || needed.is_empty() || body.is_empty() {
        return frame;
    }
    let words = div()
        .id("copy-review")
        .p(S)
        .bg(c.well)
        .border(HAIRLINE_WIDTH)
        .border_color(c.field_border)
        .child(mono(body));
    frame
        .child(kit::group_heading("Review Markdown", 0, false))
        .child(words)
}
