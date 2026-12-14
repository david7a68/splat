//! The close prompt (`Splat::close_prompt`): what closing would lose, by name, and the ways on.
//! Its words and choices: the title and actions depend on whether only a
//! recording or processing runs, only the run could not be saved, or only sync has not finished.
use super::{SplatRoot, kit, theme};
use crate::gui::kit::flex_row;
use crate::{CloseState, CloseWork, Page, SettingsTab};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use theme::S;

/// Keep the original focus through retries and the move from Apply to the close prompt.
/// The handle goes away with this window's prompt.
fn cancel_close(window: &mut Window, cx: &mut Context<SplatRoot>) -> kit::OnAct {
    let origin = window
        .use_keyed_state("close-origin", cx, |window, cx| window.focused(cx))
        .read(cx)
        .clone();
    let cancel = cx.listener(move |root, _: &(), window, cx| {
        root.app.close_state = CloseState::Open;
        if let Some(origin) = &origin {
            window.focus(origin, cx);
        }
        cx.notify();
    });
    std::rc::Rc::new(move |window, cx| cancel(&(), window, cx))
}

/// Keep the window alive for the worker, and let the DM cancel the close at any time.
pub fn waiting(window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let stay = cancel_close(window, cx);
    let escape = stay.clone();
    kit::Dialog::new("closing-after-apply", "Closing after Apply")
        .child(kit::body_text(
            "Splat is writing campaign files. It will stay open if a write fails.",
        ))
        .action(
            kit::Button::secondary("stay-open", "Stay open")
                .on_click(move |_, window, cx| stay(window, cx)),
        )
        .on_escape(move |window, cx| escape(window, cx))
        .present(window, cx)
}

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
        app.close_state = CloseState::Open;
        // The rest of the window was drawn for an open prompt: draw it again. GPUI drops a
        // `notify` asked for while it draws; a next-frame callback it keeps.
        crate::gui::kit::refresh_next_frame(window);
        return div().into_any_element();
    }
    let saved_party = app.recovery.campaign_saved()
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
    let stops = items
        .iter()
        .any(|(_, work)| matches!(work, CloseWork::Background));
    let loses = items
        .iter()
        .any(|(_, work)| work.loses_on_close(saved_party));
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
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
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
            if loses {
                "Unsaved changes"
            } else {
                "Before you close"
            },
            if loses { "Keep editing" } else { "Stay open" },
            if loses {
                "Close and lose changes"
            } else if stops {
                "Stop and close"
            } else {
                "Close now"
            },
            if saved_party {
                "Splat keeps unsent sheet changes on this computer and asks before sending them when you return."
            } else if sync_loss {
                "Finish sync before closing to keep your changes to the sheet."
            } else {
                ""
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
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if !only_sync
        || conflict.is_none()
        || sync_loss
        || app
            .encounters
            .run()
            .is_some_and(|run| run.syncs.values().any(|sync| sync.awaiting_action()))
    {
        for (item, work) in &items {
            if !matches!(work, CloseWork::Recovery) {
                dialog = dialog.child(kit::body_text(item.clone()));
            }
        }
    }
    for saved in &root.close_saved {
        dialog = dialog.child(kit::secondary_text(format!("Saved “{saved}”.")));
    }
    // A named editor can already own the only unsaved work. Keep its Save
    // action and still explain why the local copy failed.
    if app.recovery.error().is_some() {
        dialog = dialog.child(super::recovery::fault_details(
            app,
            root.copied_draft.as_ref(),
            cx,
        ));
    }
    if !advice.is_empty() {
        dialog = dialog.child(kit::secondary_text(advice));
    }
    if only_run_unsaved
        && let Some(failure) = app
            .encounters
            .run()
            .and_then(|run| run.copy_failure.as_ref())
    {
        dialog = dialog.child(kit::body_text(failure.clone()));
    }
    // The recovery actions above the line (`close_recovery_actions`): Open Settings before
    // Review conflict.
    let (review, connect) = (
        (only_sync || sync_loss) && conflict.is_some(),
        (only_party || only_sync || sync_loss) && signed_out,
    );
    if review || connect {
        let mut recovery = flex_row().gap(S).pt(S);
        if connect {
            recovery = recovery.child(
                kit::Button::secondary("close-connect", "Open Settings").on_click(kit::clicked(
                    cx,
                    |root| {
                        root.app.page = Page::Settings;
                        root.app.settings_tab = SettingsTab::default();
                        root.app.settings.focus_sign_in();
                        root.app.close_state = CloseState::Open;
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
                        root.app.close_state = CloseState::Open;
                    },
                )),
            );
        }
        dialog = dialog.child(recovery);
    }
    let first = items[0].1;
    let stay_here = (!loses && !background && !only_party && !only_sync)
        || matches!(first, CloseWork::Background | CloseWork::Recovery);
    if loses && !only_sync && !only_run_unsaved && !stay_here {
        let place = match first {
            CloseWork::AddCampaign => "Add campaign in Settings",
            CloseWork::Entry | CloseWork::Packages | CloseWork::Library => "Library",
            CloseWork::Settings(form) => form.place().0.name(),
            CloseWork::Session(_) => Page::Sessions.name(),
            CloseWork::WorldNpc | CloseWork::World(_) => Page::World.name(),
            CloseWork::LookupNpc | CloseWork::Lookup(_) => "Lookup",
            CloseWork::Page(page) => page.name(),
            CloseWork::Run | CloseWork::Sync { .. } => Page::Run.name(),
            CloseWork::Character
            | CloseWork::PartyInventory
            | CloseWork::PartyAction
            | CloseWork::PartySync => Page::Party.name(),
            CloseWork::Background | CloseWork::Recovery => unreachable!(),
        };
        let next = if items.len() == 1 {
            format!("Keep editing opens {place}.")
        } else {
            format!("Keep editing opens the first item in {place}.")
        };
        dialog = dialog.child(kit::secondary_text(format!(
            "{next} Press Escape to stay here."
        )));
    }
    let stay = cancel_close(window, cx);
    let keep_on_escape = stay.clone();
    dialog = dialog.on_escape(move |window, cx| keep_on_escape(window, cx));
    if loses {
        dialog = dialog.destructive(
            kit::Button::destructive("close-discard", discard_label)
                .on_click(cx.listener(|root, _, window, cx| discard_and_close(root, window, cx))),
        );
    }
    let keep = kit::Button::secondary("close-keep", keep_label);
    dialog = dialog.action(if stay_here {
        keep.on_click(move |_, window, cx| stay(window, cx))
    } else {
        keep.on_click(cx.listener(move |root, _, _, cx| {
            root.app.close_state = CloseState::Open;
            resume(root, first);
            cx.notify();
        }))
    });
    if only_run_unsaved {
        dialog = dialog.action(
            kit::Button::primary("close-save-new", "Save as a new file and close").on_click(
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
                        Some(Err(_)) => cx.notify(),
                        None => {
                            root.app.close_state = CloseState::Open;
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
                    let pending: Vec<_> = root
                        .app
                        .sessions
                        .edited_files()
                        .filter(|(_, draft)| draft.unsaved())
                        .map(|(_, draft)| draft.path.clone())
                        .collect();
                    let saved = root.app.save_for_close();
                    for (_, draft) in root.app.sessions.edited_files() {
                        if !draft.unsaved() && pending.contains(&draft.path) {
                            root.close_saved.push(
                                draft
                                    .path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            );
                        }
                    }
                    if saved && root.should_close(window, cx) {
                        window.remove_window();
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

/// The rail and Keep editing lead to the same reader, note or form.
pub(super) fn resume(root: &mut SplatRoot, work: CloseWork) {
    let app = &mut root.app;
    match work {
        CloseWork::AddCampaign => {
            app.campaigns.focus_add();
            app.settings_tab = SettingsTab::Account;
            app.page = Page::Settings;
        }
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
            if form == crate::SettingsForm::Recording
                && app.processing.key_close_warning().is_some()
            {
                app.processing.focus_key = None;
                root.pages.settings.recording.resume_key();
            }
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
        CloseWork::Page(Page::Campaign) => {
            let path = app
                .campaign_content
                .dirty_repairs()
                .next()
                .map(str::to_owned);
            if let Some(path) = path {
                resume_campaign_repair(root, &path);
            }
        }
        CloseWork::Page(Page::World) => {
            let path = app.world_page.dirty_repairs().next().map(str::to_owned);
            if let Some(path) = path {
                resume_repair(root, &path);
            }
        }
        CloseWork::Page(page) => {
            app.page = page;
            if page == Page::Encounters {
                app.encounters.refocus_draft();
            }
        }
        CloseWork::Run | CloseWork::Sync { .. } => app.page = Page::Run,
        CloseWork::Character | CloseWork::PartyInventory | CloseWork::PartyAction => {
            app.page = Page::Party
        }
        CloseWork::PartySync => super::pages::party::review_changes(root),
        CloseWork::Background | CloseWork::Recovery => {}
    }
}

pub(super) fn resume_campaign_repair(root: &mut SplatRoot, path: &str) {
    if root
        .app
        .campaign_content
        .dirty_repairs()
        .any(|held| held == path)
    {
        root.app.page = Page::Campaign;
        root.app.set_campaign_tab(crate::CampaignTab::Packages);
        root.pages.campaigns.repairs_open.insert(path.to_owned());
        root.pages.campaigns.focus_repair = Some(path.to_owned());
    }
}

pub(super) fn resume_repair(root: &mut SplatRoot, path: &str) {
    let app = &mut root.app;
    if let Some(campaign) = app.campaigns.active_campaign()
        && app.world_page.dirty_repairs().any(|held| held == path)
    {
        app.page = Page::World;
        app.world_page.press_repair(&campaign, path);
    }
}

/// Close and lose what is unsaved.
fn discard_and_close(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if root.request_close(true, window, cx) {
        window.remove_window();
    }
}
