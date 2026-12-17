//! The copy dialog (`copy_dialog::CopyDialog`): where a copy of an entry goes, its name and
//! folder, what it also copies, then its result with the next steps.
use super::act;
use crate::copy_dialog::{Approval, CopyDialog};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{HAIRLINE_WIDTH, S, Type, XS, colors};
use crate::gui::{SplatRoot, kit};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let (draft_key, draft) = root.app.encounters.library_destination().unzip();
    let destinations = CopyDialog::destinations(&root.app.campaigns);
    let Some(dialog) = root.app.copy_dialog.as_mut() else {
        return div().into_any_element();
    };
    dialog.draft = draft;
    let blocked = dialog.prepare(&destinations, &root.ctx);
    // The Folder combo keeps its suggestions in the page's state, so it is built before the
    // dialog is borrowed for the rest.
    let folder = folder_combo(root, &destinations, window, cx);
    let campaigns = &root.app.campaigns;
    let Some(dialog) = root.app.copy_dialog.as_mut() else {
        return div().into_any_element();
    };
    let title = if dialog.completed().is_some() {
        "Copied".to_owned()
    } else {
        format!("Copy “{}” to…", dialog.source_name())
    };
    let mut frame = kit::Dialog::new("copy-entry", title).on_escape(act(cx, |root, _, cx| {
        let ctx = root.ctx.clone();
        root.app.follow_copy_dialog(&ctx, false);
        cx.notify();
    }));
    let discarded = root.app.copy_drafts.discard_result(dialog);
    if let Some((message, path, add_to)) = dialog.completed() {
        let mut result = div()
            .id("copy-result")
            .child(kit::Message::new(kit::Tone::Success, message.to_owned()));
        if let Some(path) = path {
            result = result.with_tooltip(path.display().to_string());
        }
        frame = frame.child(result);
        if let Some(error) = dialog.add_error() {
            frame = frame.child(kit::Message::new(kit::Tone::Error, error.to_owned()));
        }
        if let Some(campaign) = dialog.other_campaign() {
            frame = frame.child(kit::body_text(format!(
                "Open {campaign} to edit this copy."
            )));
            if let Some(path) = path {
                frame = frame.child(kit::secondary_text(path.display().to_string()));
            }
        }
        if let Some(error) = dialog.choice_error() {
            frame = frame.child(
                kit::Message::new(
                    kit::Tone::Error,
                    format!("Could not choose this copy for the campaign. {error}"),
                )
                .action(
                    kit::Button::secondary("copy-retry-choice", "Try again")
                        .name("Try again to choose for this campaign")
                        .on_click(kit::clicked(cx, |root| {
                            if let Some(dialog) = &mut root.app.copy_dialog {
                                dialog.retry_choice(&root.app.campaigns);
                            }
                            follow(root);
                        })),
                ),
            );
        }
        frame = frame
            .action(
                kit::Button::quiet("copy-close", "Close").on_click(kit::clicked(cx, |root| {
                    let ctx = root.ctx.clone();
                    root.app.follow_copy_dialog(&ctx, false);
                })),
            )
            .action(
                kit::Button::secondary("copy-another", "Copy again to…").on_click(kit::clicked(
                    cx,
                    |root| {
                        if let Some(dialog) = &mut root.app.copy_dialog {
                            dialog.copy_another(&root.app.campaigns, &root.ctx);
                        }
                    },
                )),
            );
        if dialog.other_campaign().is_none() {
            let edit = if add_to.is_some() {
                kit::Button::secondary("copy-edit", "Edit the copy")
            } else {
                kit::Button::primary("copy-edit", "Edit the copy")
            };
            frame = frame.action(edit.on_click(kit::clicked(cx, |root| {
                if let Some(dialog) = &mut root.app.copy_dialog {
                    dialog.edit_the_copy();
                }
                let ctx = root.ctx.clone();
                root.app.follow_copy_dialog(&ctx, false);
            })));
        }
        if let (Some(draft), Some(key)) = (add_to, draft_key) {
            frame = frame.action(
                kit::Button::primary("copy-add-to-draft", format!("Add to {draft}")).on_click(
                    kit::clicked(cx, move |root| {
                        if let Some((id, name, destination)) = root
                            .app
                            .copy_dialog
                            .as_mut()
                            .and_then(|dialog| dialog.draft_creature(&root.app.campaigns))
                            && super::add_to_draft(root, key, id, name, destination)
                        {
                            let ctx = root.ctx.clone();
                            root.app.follow_copy_dialog(&ctx, false);
                        }
                    }),
                ),
            );
        }
        // The result's refresh, after the dialog draws.
        follow(root);
        return frame.present(window, cx);
    }
    frame = frame.child(kit::body_text("This makes a separate copy you can change."));
    frame = frame.child(kit::gap(XS));
    let destination = dialog.selected(&destinations);
    frame = frame.child(kit::field(
        "Destination",
        None,
        None,
        kit::Dropdown::keyed(
            "copy-destination",
            "Destination",
            destinations.iter().map(|d| (d.key(), d.words())),
            dialog.destination(),
        )
        .on_select(kit::on_edit(cx, |root, key: &(bool, uuid::Uuid)| {
            if let Some(dialog) = &mut root.app.copy_dialog {
                dialog.set_destination(Some(*key));
            }
        })),
    ));
    // The dialog opens with the copy's name selected, so typing replaces it.
    let focus_name = dialog.take_focus_name();
    let approval = dialog.approval();
    let enter = approval.clone();
    frame = frame.child(kit::field(
        "Copy name",
        None,
        None,
        kit::TextField::new("copy-name", dialog.name().to_owned())
            .name("Copy name")
            .focus_selected(focus_name)
            .on_change(kit::on_edit(cx, |root, words: &str| {
                if let Some(dialog) = &mut root.app.copy_dialog {
                    dialog.set_name(words);
                }
            }))
            .on_enter(act(cx, move |root, _, cx| {
                if let Some(approval) = &enter {
                    create(root, approval);
                    cx.notify();
                }
            })),
    ));
    if let Some(destination) = destination {
        frame = frame.child(kit::field(
            "Folder",
            Some(gpui::SharedString::new_static(super::forms::FOLDER_HELP)),
            None,
            folder,
        ));
        if dialog.whole(destination) {
            frame = frame.child(kit::help(
                "The campaign already includes every entry in this package.",
            ));
        } else if !destination.is_campaign() && campaigns.active_campaign().is_some() {
            frame = frame.child(
                kit::v_flex()
                    .gap(XS)
                    .child(
                        kit::Checkbox::new("copy-used", "Choose for this campaign", dialog.used())
                            .on_click(kit::clicked(cx, |root| {
                                if let Some(dialog) = &mut root.app.copy_dialog {
                                    dialog.toggle_used();
                                }
                            })),
                    )
                    .child(kit::help(
                        "Adds the copy to this campaign’s package choices.",
                    )),
            );
        }
    }
    if let Some(line) = discarded {
        let message = kit::Message::new(line.tone, line.words.clone());
        let undo = kit::Undo::new(
            &kit::UndoScope::new("copy-entry"),
            line.ticket_order(),
            kit::Button::quiet("copy-undo-discard", "Undo discard"),
            act(cx, move |root, _, cx| {
                if let Some(dialog) = &mut root.app.copy_dialog
                    && let Some(ticket) = line.press_undo().and_then(|press| press.ticket)
                {
                    root.app.copy_drafts.undo_discard(dialog, ticket);
                    cx.notify();
                }
            }),
        );
        frame = frame.child(message.action(undo));
    }
    if dialog.changed() {
        frame = frame.action(
            kit::Button::destructive("copy-discard", "Discard draft").on_click(kit::clicked(
                cx,
                |root| {
                    if let Some(dialog) = &mut root.app.copy_dialog {
                        root.app.copy_drafts.discard(dialog);
                    }
                },
            )),
        );
    }
    let label = if dialog.changed() {
        "Keep draft"
    } else {
        "Cancel"
    };
    let cancel = kit::Button::quiet("copy-cancel", label).on_click(kit::clicked(cx, |root| {
        let ctx = root.ctx.clone();
        root.app.follow_copy_dialog(&ctx, false);
    }));
    // Changing advice follows the fields so the caret stays put while the DM types.
    if let Some(words) = crate::copy_dialog::same_name_warning(dialog) {
        frame = frame.child(kit::help(words));
    }
    let Some((approval, destination)) = approval.zip(destination) else {
        let reason = if let Some(error) = dialog.error() {
            let mut failure = kit::Message::new(kit::Tone::Error, error.to_owned());
            if let Some(url) = dialog
                .dependency_folder()
                .and_then(crate::design::outcome::file_url)
            {
                failure = failure.action(
                    kit::link("copy-folder-link", "Show folder")
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            frame = frame.child(failure.action(
                kit::Button::secondary("copy-retry", "Try again").on_click(kit::clicked(
                    cx,
                    |root| {
                        if let Some(dialog) = &mut root.app.copy_dialog {
                            dialog.retry(&root.app.campaigns, &root.ctx);
                        }
                    },
                )),
            ));
            error
        } else {
            let reason = blocked.unwrap_or("Review the copy first.");
            frame = frame.child(kit::secondary_text(reason));
            reason
        };
        return frame
            .action(cancel)
            .action(kit::Button::primary("copy-create", "Copy").blocked(Some(reason.to_owned())))
            .present(window, cx);
    };
    let review = approval.review();
    let plan = &review.plan;
    frame = frame.child(kit::rule()).child(
        div()
            .id("copy-path")
            .with_tooltip(format!(
                "Will create {}",
                plan.root.join(&plan.relative).display()
            ))
            .child(kit::secondary_text(
                destination.preview_path(&plan.relative),
            )),
    );
    for (dependency, entry) in plan.shared.iter().zip(&review.shared_names) {
        frame = frame.child(kit::secondary_text(if plan.shared.len() == 1 {
            format!(
                "Also copies {entry}, because {} links to it.",
                dialog.source_name()
            )
        } else {
            format!("Also copies {entry}, because a copied entry links to it.")
        }));
        frame = frame.child(kit::secondary_text(
            destination.preview_path(&dependency.relative),
        ));
    }
    if plan.dependencies.is_empty() {
        frame = frame.child(kit::secondary_text("Copies no other entry."));
    } else if review.show_requirements {
        frame = frame.child(kit::group_heading(
            &format!("Required entries: {}", plan.dependencies.len()),
            0,
            false,
        ));
        for name in &plan.dependencies {
            frame = frame.child(kit::body_text(name.clone()));
        }
    }
    let mut files = kit::Section::new("copy-files", "Review files and fields", dialog.review_files)
        .on_toggle(kit::on_edit(cx, |root, show: &bool| {
            if let Some(dialog) = &mut root.app.copy_dialog {
                dialog.review_files = *show;
            }
        }));
    if dialog.review_files {
        for (path, text) in review.files() {
            files = files
                .child(kit::group_heading(path, 0, false))
                .child(kit::text(Type::Mono, c.text, text.clone()));
        }
    }
    frame = frame.child(files);
    if !dialog.review_files
        && !plan.dependencies.is_empty()
        && let Some((_, body)) = crate::sessions::split_note(&plan.text)
        && !body.trim().is_empty()
    {
        frame = frame
            .child(kit::group_heading("Review Markdown", 0, false))
            .child(
                div()
                    .id("copy-review")
                    .p(S)
                    .bg(c.well)
                    .border(HAIRLINE_WIDTH)
                    .border_color(c.field_border)
                    .child(kit::text(Type::Mono, c.text, body.trim_start().to_owned())),
            );
    }
    let label = if plan.shared.is_empty() {
        "Copy".to_owned()
    } else {
        format!("Copy {} entries", plan.shared.len() + 1)
    };
    let choice_block = dialog.choice_block(&destinations, campaigns);
    if let Some(reason) = choice_block {
        frame = frame.child(kit::help(reason));
    }
    let commit = kit::Button::primary("copy-create", label)
        .blocked(choice_block)
        .on_click(kit::clicked(cx, move |root| create(root, &approval)));
    frame.action(cancel).action(commit).present(window, cx)
}

/// Enter in the name and the button both require the current, reviewed plan.
fn create(root: &mut SplatRoot, approval: &Approval) {
    if let Some(dialog) = &mut root.app.copy_dialog {
        dialog.create(approval, &root.app.campaigns);
    }
    follow(root);
}

/// What the dialog asked of the app (a refresh after a copy) after it draws.
fn follow(root: &mut SplatRoot) {
    let ctx = root.ctx.clone();
    root.app.follow_copy_dialog(&ctx, true);
}

/// The copy's Folder (`forms::folder_combo` over the chosen destination's folders), when a
/// destination is chosen.
fn folder_combo(
    root: &mut SplatRoot,
    destinations: &[crate::copy_dialog::Destination],
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let Some(dialog) = &root.app.copy_dialog else {
        return div().into_any_element();
    };
    let Some(at) = dialog.selected(destinations).map(|d| d.path.clone()) else {
        return div().into_any_element();
    };
    let folder = dialog.folder().to_owned();
    super::forms::folder_combo(
        root,
        "copy-folder",
        &folder,
        move |_, kept| {
            kept.is_none_or(|(kept, kind)| kept != at || !kind.is_empty())
                .then(|| {
                    (
                        at.clone(),
                        String::new(),
                        crate::library::folder_choices(&at, None),
                    )
                })
        },
        |root, words| {
            if let Some(dialog) = &mut root.app.copy_dialog {
                dialog.set_folder(words);
            }
        },
        window,
        cx,
    )
}
