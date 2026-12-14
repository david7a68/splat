//! The close prompt (`Splat::close_prompt`): what closing would lose, by name, and the ways on.
//! Its words and choices: the title and actions depend on whether only a
//! recording or processing runs, only the run could not be saved, or only sync has not finished.
use super::{SplatRoot, kit, theme};
use crate::gui::kit::flex_row;
use crate::{CloseState, CloseWork, Page, SettingsTab};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use theme::S;

impl CloseWork {
    pub(super) fn place(self) -> Option<&'static str> {
        Some(match self {
            Self::AddCampaign => "Add campaign in Settings",
            Self::Entry | Self::Packages | Self::Library => "Library",
            Self::Settings(form) => form.place().page().name(),
            Self::RecordingKey => crate::SettingsForm::Recording.place().page().name(),
            Self::Session(_) | Self::SessionFiles => Page::Sessions.name(),
            Self::WorldNpc | Self::World(_) | Self::WorldRepair => Page::World.name(),
            Self::LookupNpc | Self::Lookup(_) => "Lookup",
            Self::CampaignRepair => Page::Campaign.name(),
            Self::EncounterDraft => Page::Encounters.name(),
            Self::Timeline => Page::Timeline.name(),
            Self::Run | Self::Sync { .. } => Page::Run.name(),
            Self::Character | Self::PartyInventory | Self::PartyAction | Self::PartySync => {
                Page::Party.name()
            }
            Self::Background | Self::Recovery => return None,
        })
    }
}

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

/// A request to open a draft is always separate from the safe default.
enum Keep {
    Stay(&'static str),
    Review(&'static str),
    Edit(&'static str),
}

/// Draw the prompt, or end it when nothing is left to lose.
pub fn prompt(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let app = &mut root.app;
    let Some(shown) = crate::recovery::CloseReview::read(app).map(std::rc::Rc::new) else {
        return div().into_any_element();
    };
    let items = shown.items();
    // Sync finished, or a draft was saved, while the prompt was open.
    let Some(first) = shown.resume() else {
        app.close_state = CloseState::Open;
        // The rest of the window was drawn for an open prompt: draw it again. GPUI drops a
        // `notify` asked for while it draws; a next-frame callback it keeps.
        crate::gui::kit::refresh_next_frame(window);
        return div().into_any_element();
    };
    let saved_party = shown.saved_party();
    let only_party = saved_party
        && items
            .iter()
            .all(|(_, work)| matches!(work, CloseWork::PartySync));
    let only_sync = matches!(items, [(_, CloseWork::Sync { .. })]);
    let conflict = app.encounters.run().and_then(|run| run.strip().conflict);
    let only_run_unsaved = matches!(items, [(_, CloseWork::Run)]);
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
    let can_save = app.can_save_on_close(items);
    let signed_out = app.settings.signed_out();
    let (title, keep, discard_label, advice) = if background {
        (
            if app.sessions.recording() {
                "Recording has not finished"
            } else {
                "Processing has not finished"
            },
            if app.sessions.recording() {
                Keep::Stay("Keep recording")
            } else {
                Keep::Stay("Keep processing")
            },
            "Stop and close",
            "",
        )
    } else if only_party {
        (
            splat_party::combat_sync::UNSENT_SHEET_CHANGES,
            Keep::Review("Review sheet changes"),
            "Close now",
            "Closing keeps these changes on this computer. Splat will ask before sending them when you return.",
        )
    } else if only_run_unsaved {
        (
            "This run could not be saved",
            Keep::Review("Keep running"),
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
            Keep::Review("Keep running"),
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
            if loses && let Some(place) = first.place() {
                Keep::Edit(place)
            } else {
                Keep::Stay("Stay open")
            },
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
    if can_save {
        // Keep room for four actions even with a wider system font.
        dialog = dialog.wide(theme::FORM_WIDTH + theme::XXL);
    }
    if !only_sync
        || conflict.is_none()
        || sync_loss
        || app
            .encounters
            .run()
            .is_some_and(|run| run.syncs.values().any(|sync| sync.awaiting_action()))
    {
        for (item, work) in items {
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
    let stay = cancel_close(window, cx);
    let keep_on_escape = stay.clone();
    dialog = dialog.on_escape(move |window, cx| keep_on_escape(window, cx));
    let discard = shown.clone();
    let close = cx.listener(move |root, _, window, cx| {
        if discard.discard(&mut root.app) {
            window.remove_window();
        } else {
            root.ctx.request_repaint();
            cx.notify();
        }
    });
    let cancel = |label| {
        kit::Button::secondary("close-stay", label).on_click(move |_, window, cx| stay(window, cx))
    };
    let resume_button = |button: kit::Button| {
        let reviewed = shown.clone();
        button.on_click(cx.listener(move |root, _, _, cx| {
            if reviewed.current(&root.app) {
                root.app.close_state = CloseState::Open;
                resume(root, first);
            }
            cx.notify();
        }))
    };
    dialog = match keep {
        Keep::Stay(label) => dialog.action(cancel(label)),
        Keep::Review(label) => {
            dialog.action(resume_button(kit::Button::secondary("close-keep", label)))
        }
        Keep::Edit(place) => {
            let next = if items.len() == 1 {
                format!("Keep editing opens {place}.")
            } else {
                format!("Keep editing opens the first item at risk in {place}.")
            };
            let edit = kit::Button::secondary("close-keep", "Keep editing")
                .name(format!("Keep editing in {place}"));
            dialog
                .child(kit::secondary_text(format!(
                    "{next} Press Escape to stay here."
                )))
                .action(cancel("Stay here"))
                .action(resume_button(edit))
        }
    };
    if only_run_unsaved {
        dialog = dialog.action(
            kit::Button::primary("close-save-new", "Save as a new file and close").on_click(
                cx.listener(move |root, _, window, cx| {
                    if root.app.campaign_content.applying() || !shown.current(&root.app) {
                        cx.notify();
                        return;
                    }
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
                            if root.app.recovery.error().is_none() && root.should_close(window, cx)
                            {
                                window.remove_window();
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
                move |root, _, window, cx| {
                    if root.app.campaign_content.applying() || !shown.current(&root.app) {
                        cx.notify();
                        return;
                    }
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
    }
    if loses {
        dialog = dialog
            .destructive(kit::Button::destructive("close-discard", discard_label).on_click(close));
    } else if !only_run_unsaved && !can_save {
        dialog =
            dialog.action(kit::Button::secondary("close-discard", discard_label).on_click(close));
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
        CloseWork::Settings(crate::SettingsForm::Recording) | CloseWork::RecordingKey => {
            app.open_tab(crate::SettingsForm::Recording.place());
            if app.processing.key_close_warning().is_some() {
                app.processing.clear_focus();
                root.pages.settings.recording.resume_key();
            }
        }
        CloseWork::Settings(form) => {
            app.open_tab(form.place());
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
        CloseWork::CampaignRepair => {
            let path = app
                .campaign_content
                .dirty_repairs()
                .next()
                .map(str::to_owned);
            if let Some(path) = path {
                resume_campaign_repair(root, &path);
            }
        }
        CloseWork::WorldRepair => {
            let path = app.world_page.dirty_repairs().next().map(str::to_owned);
            if let Some(path) = path {
                resume_repair(root, &path);
            }
        }
        CloseWork::EncounterDraft => {
            app.page = Page::Encounters;
            app.encounters.refocus_draft();
        }
        CloseWork::Timeline => app.page = Page::Timeline,
        CloseWork::SessionFiles => app.page = Page::Sessions,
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
