//! The close prompt (`Splat::close_prompt`): what closing would lose, by name, and the ways on.
//! Its words and choices: the title and actions depend on whether only a
//! recording or processing runs, only the run could not be saved, or only sync has not finished.
use super::{SplatRoot, kit, theme};
use crate::gui::kit::flex_row;
use crate::{CloseWork, Page, SettingsTab};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use theme::S;

/// Draw the prompt, or end it when nothing is left to lose.
pub fn prompt(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let items = app.unsaved_items();
    // Sync finished, or a draft was saved, while the prompt was open.
    if items.is_empty() {
        app.confirm_close = false;
        // The rest of the window was drawn for an open prompt: draw it again. GPUI drops a
        // `notify` asked for while it draws; a next-frame callback it keeps.
        crate::gui::kit::refresh_next_frame(window);
        return div().into_any_element();
    }
    let saved_party = app.recovery.campaign.is_some()
        && app.recovery.error().is_none()
        && items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::PartySync));
    let only_party = saved_party
        && items
            .iter()
            .all(|(_, work)| matches!(work, CloseWork::PartySync));
    let only_sync = matches!(items.as_slice(), [(_, CloseWork::Sync { .. })]);
    let conflict = app.encounters.run().and_then(|run| run.strip().conflict);
    let only_run_unsaved = matches!(items.as_slice(), [(_, CloseWork::Run)]);
    let sync_loss = items
        .iter()
        .any(|(_, work)| matches!(work, CloseWork::Sync { loses: true }));
    let background = items
        .iter()
        .all(|(_, work)| matches!(work, CloseWork::Background));
    let can_save = app.can_save_on_close(&items);
    let signed_out = app.settings.signed_out();
    let (title, keep_label, discard_label, advice) = if background {
        (
            if app.sessions.recording() {
                "Recording has not finished"
            } else {
                "Processing has not finished"
            },
            if app.sessions.recording() {
                "Keep recording"
            } else {
                "Keep processing"
            },
            "Stop and close",
            "",
        )
    } else if only_party {
        (
            "Unconfirmed sheet changes",
            "Review sheet changes",
            "Close now",
            "Closing keeps these changes on this computer. Splat will ask before sending them when you return.",
        )
    } else if only_run_unsaved {
        (
            "This run could not be saved",
            "Keep running",
            "Close and lose changes",
            "Closing loses changes since the last save.",
        )
    } else if only_sync {
        (
            if conflict.is_some() {
                "Sync conflict"
            } else if signed_out {
                "Changes not sent to D&D Beyond"
            } else {
                "Sync has not finished"
            },
            "Keep running",
            if sync_loss {
                "Close and lose changes"
            } else {
                "Close now"
            },
            if sync_loss && conflict.is_some() {
                "Review the conflict. Wait for D&D Beyond to confirm your changes before closing."
            } else if sync_loss && signed_out {
                "Connect and finish sync before closing to keep these changes."
            } else if sync_loss {
                "Keep running and finish sync before closing to keep these changes."
            } else if conflict.is_some()
                && let Some(advice) = app
                    .encounters
                    .run()
                    .and_then(|run| run.conflict_advice(false))
            {
                advice
            } else if signed_out {
                "Connect to send these changes. Closing keeps the saved run."
            } else {
                "Keep running to finish sync. Closing keeps the saved run."
            },
        )
    } else {
        (
            "Unsaved changes",
            "Keep editing",
            "Discard and close",
            if saved_party {
                "Closing keeps the Party sheet edits on this computer. Other unsaved changes will be lost."
            } else if sync_loss {
                "Finish sync before closing to keep your changes to the sheet."
            } else if can_save {
                "Save and close, keep editing, or close and lose these changes."
            } else {
                "Keep editing, or close and lose these changes."
            },
        )
    };
    let title = if background {
        app.sessions
            .recording_label()
            .map(|label| format!("“{label}” is recording"))
            .or_else(|| {
                app.sessions
                    .processing_label()
                    .map(|label| format!("“{label}” is processing"))
            })
            .unwrap_or_else(|| title.to_owned())
    } else if only_sync && let Some(name) = &conflict {
        format!("{name} has a sync conflict")
    } else {
        title.to_owned()
    };
    let loses = !background && !only_party && (!only_sync || sync_loss);
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if !only_sync
        || conflict.is_none()
        || sync_loss
        || app
            .encounters
            .run()
            .is_some_and(|run| run.syncs.values().any(|sync| sync.awaiting_action()))
    {
        for (item, ..) in &items {
            dialog = dialog.child(kit::body_text(item.clone()));
        }
    }
    // A named editor can already own the only unsaved work. Keep its Save
    // action and still explain why the local copy failed.
    if !items
        .iter()
        .any(|(_, work)| matches!(work, CloseWork::Recovery))
    {
        for error in app.recovery.errors() {
            dialog = dialog.child(kit::secondary_text(error.to_owned()));
        }
    }
    if !advice.is_empty() {
        dialog = dialog.child(kit::secondary_text(advice));
    }
    // The recovery actions above the line (`close_recovery_actions`): Connect to sync before
    // Review conflict.
    let (review, connect) = (
        (only_sync || sync_loss) && conflict.is_some(),
        (only_party || only_sync || sync_loss) && signed_out,
    );
    if review || connect {
        let mut recovery = flex_row().gap(S).pt(S);
        if connect {
            recovery = recovery.child(
                kit::Button::secondary("close-connect", "Connect to sync").on_click(kit::clicked(
                    cx,
                    |root| {
                        root.app.page = Page::Settings;
                        root.app.settings_tab = SettingsTab::default();
                        root.app.settings.focus_sign_in();
                        root.app.confirm_close = false;
                    },
                )),
            );
        }
        if review {
            recovery = recovery.child(
                kit::Button::secondary("close-review", "Review conflict").on_click(kit::clicked(
                    cx,
                    |root| {
                        super::pages::run::review_conflict(root, None);
                        root.app.lookup.open = false;
                        root.app.sessions.notes_open = false;
                        root.app.page = Page::Run;
                        root.app.confirm_close = false;
                    },
                )),
            );
        }
        dialog = dialog.child(recovery);
    }
    let keep = cx.listener(move |root, _, _, cx| keep_editing(root, cx));
    let keep_on_escape = cx.listener(move |root, _: &(), _, cx| keep_editing(root, cx));
    dialog = dialog.on_escape(move |window, cx| keep_on_escape(&(), window, cx));
    if loses {
        dialog = dialog.destructive(
            kit::Button::destructive("close-discard", discard_label)
                .on_click(cx.listener(|root, _, window, cx| discard_and_close(root, window, cx))),
        );
    }
    dialog = dialog.action(kit::Button::secondary("close-keep", keep_label).on_click(keep));
    if only_run_unsaved {
        dialog = dialog.action(
            kit::Button::primary("close-save-new", "Save as a new run and close").on_click(
                cx.listener(|root, _, window, cx| {
                    let saved = root
                        .app
                        .encounters
                        .run_mut()
                        .map(|run| run.save_as_new_run());
                    match saved {
                        Some(Ok(())) => {
                            // The copy has a new id and file. Remember both
                            // before the window can disappear.
                            root.checkpoint();
                            root.remember(cx);
                            if root.app.recovery.error().is_none() {
                                discard_and_close(root, window, cx);
                            } else {
                                cx.notify();
                            }
                        }
                        _ => {
                            root.app.confirm_close = false;
                            root.app.page = Page::Run;
                            cx.notify();
                        }
                    }
                }),
            ),
        );
    } else if can_save {
        dialog = dialog.action(
            kit::Button::primary("close-save", "Save and close").on_click(cx.listener(
                |root, _, window, cx| {
                    if root.app.save_for_close() && root.should_close(window, cx) {
                        root.app.confirm_close = false;
                        root.close_window(window, cx);
                    }
                    cx.notify();
                },
            )),
        );
    } else if !loses {
        dialog = dialog.action(
            kit::Button::secondary("close-discard", discard_label)
                .on_click(cx.listener(|root, _, window, cx| discard_and_close(root, window, cx))),
        );
    }
    dialog.present(window, cx)
}

/// Keep editing: the prompt closes, and the first thing named is where the DM goes.
fn keep_editing(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let app = &mut root.app;
    app.confirm_close = false;
    if let Some((_, work)) = app.unsaved_items().first() {
        resume(root, *work);
    }
    cx.notify();
}

/// The rail and Keep editing lead to the same reader, note or form.
pub(super) fn resume(root: &mut SplatRoot, work: CloseWork) {
    let app = &mut root.app;
    match work {
        CloseWork::Entry => {
            app.page = Page::Library;
            app.library.open_new_entry();
        }
        CloseWork::Packages => {
            app.page = Page::Library;
            if !app.library.forms().0 {
                app.library.toggle_package_form();
            }
        }
        CloseWork::Library => {
            app.page = Page::Library;
            app.library.refocus_draft();
        }
        CloseWork::Settings(form) => {
            let (page, tab) = form.place();
            app.go_to(page, Some(tab));
        }
        CloseWork::Session(item) => {
            app.page = Page::Sessions;
            app.sessions.keep_editing(item);
            root.pages.sessions.focus_template = app.sessions.gv_templates_shown();
        }
        CloseWork::WorldNpc => {
            app.page = Page::World;
            app.world_page.open_held();
        }
        CloseWork::World(id) => {
            app.page = Page::World;
            app.world_page.press_note(id);
        }
        CloseWork::LookupNpc => {
            app.notes_give_way();
            app.lookup.show_generated();
        }
        CloseWork::Lookup(id) => app.open_in_lookup(id),
        CloseWork::Page(page) => {
            app.page = page;
            if page == Page::Encounters {
                app.encounters.refocus_draft();
            }
        }
        CloseWork::Run | CloseWork::Sync { .. } => app.page = Page::Run,
        CloseWork::PartySync => super::pages::party::review_changes(root),
        CloseWork::Background | CloseWork::Recovery => {}
    }
}

/// Close and lose what is unsaved.
fn discard_and_close(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app
        .recovery
        .discard_failed_writes(&root.app.unsaved_items());
    root.app.discard_on_close = true;
    root.app.confirm_close = false;
    cx.notify();
    root.close_window(window, cx);
}
