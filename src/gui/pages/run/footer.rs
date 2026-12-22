//! The messages under each body, and the dialogs that close, end or stop the sync of a fight.
use super::{on_run, on_run_plain, on_value};
use crate::encounter_run::notes::{Fix, Note};
use crate::encounter_run::{Command, FocusTarget, PartySync, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window};
use splat_party::combat_sync::SyncState;
use theme::Density;

pub(super) fn close_button(run: &Run, cx: &mut Context<SplatRoot>) -> kit::Button {
    let button = if super::is_running(run) {
        kit::Button::quiet("run-pause", "Pause fight")
    } else {
        kit::Button::quiet("run-close", "Close fight").blocked(run.close_reason())
    };
    button
        .density(Density::Read)
        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| request_close(root, cx)))
}

pub(super) fn request_close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let run = root.app.encounters.run_mut();
    if run.is_some_and(Run::request_close) {
        super::closed(root, false, cx);
    }
    cx.notify();
}

/// `Start combat sync` or `Stop sync` while the run has linked characters.
pub(super) fn sync_party(run: &Run, cx: &mut Context<SplatRoot>) -> Option<kit::Button> {
    if run.linked_participants().is_empty() {
        return None;
    }
    let stops = |run: &Run| matches!(run.party_sync_plan(), PartySync::Stop(_));
    let stopping = stops(run);
    let (label, icon, hint) = if stopping {
        (
            "Stop sync",
            icons::SYNC_OFF,
            "Stop reading and sending every linked character’s sheet until you sync again.",
        )
    } else {
        (
            splat_party::combat_sync::START_COMBAT_SYNC,
            icons::SYNC_ON,
            "Read every linked character’s sheet. A value you changed stays, and you choose.",
        )
    };
    let button = if run.ended() {
        kit::Button::secondary("run-sync-party", label)
    } else {
        kit::Button::quiet("run-sync-party", label)
    };
    let offline = !stopping && !run.connected && !run.simulate_connection;
    Some(
        button
            .icon(icon)
            .density(Density::Read)
            .hint(hint)
            .blocked(offline.then_some("Connect to D&D Beyond in Settings to sync."))
            .on_click(on_run(cx, move |run| {
                if stopping == stops(run) {
                    run.toggle_party_sync();
                    run.page.return_to_side();
                }
            })),
    )
}

/// The model's messages, each with its choices.
pub(super) fn notes(
    id: &'static str,
    notes: impl IntoIterator<Item = Note>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let cx = &*cx;
    let press = |fix: Fix| {
        kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.with_run_file(|run| run.fix(fix.clone()));
        })
    };
    notes
        .into_iter()
        .enumerate()
        .map(|(at, note)| {
            let mut message = kit::Message::new(note.tone, note.words);
            for (n, (words, fix)) in note.choices.into_iter().enumerate() {
                let id = gpui::ElementId::Name(format!("{id}-{at}-{n}").into());
                if fix == Fix::Dismiss {
                    let close = kit::IconButton::new(id, icons::CLOSE, words);
                    message = message.dismiss(close.on_click(press(fix)));
                    continue;
                }
                let button = if fix == Fix::Replace {
                    kit::Button::destructive(id, words)
                } else {
                    kit::Button::secondary(id, words)
                };
                message = message.action(button.density(Density::Read).on_click(press(fix)));
            }
            message.into_any_element()
        })
        .collect()
}

pub(super) fn dialog(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let run = root.app.encounters.run()?;
    if run.closing() {
        return Some(close_dialog(root, run, window, cx));
    }
    if run.ending() {
        return Some(end_dialog(run, window, cx));
    }
    Some(crate::gui::pages::party::sync_editor::stop_dialog(
        run.stopping()?,
        "Stop sync for this fight?",
        |root, stop| {
            if let Some(run) = root.app.encounters.run_mut() {
                run.answer_stop(stop);
            }
        },
        window,
        cx,
    ))
}

fn end_dialog(run: &Run, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let end = |run: &mut Run| {
        if run.ending() && super::is_running(run) {
            let outcome = run.outcome.trim().to_owned();
            run.dismiss_dialog();
            run.run_command(Command::End(outcome));
        }
    };
    let field = kit::TextField::new(
        ("run-outcome", run.id().as_u128() as u64),
        run.outcome.clone(),
    )
    .name("Outcome")
    .focus_selected(run.page.focus == Some(FocusTarget::Outcome))
    .on_change(on_value(cx, |run, words: &str| {
        words.clone_into(&mut run.outcome);
    }))
    .on_enter(on_run_plain(cx, end))
    .on_escape(on_run_plain(cx, Run::back_to_fight));
    kit::Dialog::new("run-end-dialog", "End fight?")
        .child(kit::secondary_text("Outcome (optional)"))
        .child(super::run_field(field))
        .on_escape(on_run_plain(cx, Run::back_to_fight))
        .action(
            kit::Button::secondary("run-keep-playing", crate::encounters::BACK_TO_FIGHT)
                .on_click(on_run(cx, Run::back_to_fight)),
        )
        .action(kit::Button::primary("run-end-confirm", "End fight").on_click(on_run(cx, end)))
        .present(window, cx)
}

/// What closing would lose, the ways to keep it, and the choices, safe first.
fn close_dialog(
    root: &SplatRoot,
    run: &Run,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let pausing = super::is_running(run);
    let (verb, closing, now) = if pausing {
        ("Pause", "Pausing", "pause")
    } else {
        ("Close", "Closing", "close")
    };
    let not_saved = run.strip().not_saved;
    let loses_draft = super::loses_draft(root);
    let stranded = run.stranded_names();
    let loss = run.sync_loss();
    let block = run.close_reason();
    let conflict = run.first_sync_in(SyncState::Conflict);
    let signed_out = run.sync_needs_sign_in() && (!stranded.is_empty() || loss.is_some());
    let title = if not_saved {
        "This fight is not saved".to_owned()
    } else if let Some(index) = conflict {
        let name = run.state().participants[index].shown_name();
        format!("{name} has a sync conflict")
    } else if signed_out {
        "Changes not sent to D&D Beyond".to_owned()
    } else if !stranded.is_empty() || block.is_some() || loss.is_some() {
        "Sync has not finished".to_owned()
    } else {
        format!("{verb} this fight?")
    };
    let mut words = Vec::new();
    if not_saved {
        words.extend(run.copy_failure.clone());
        words.extend(run.save_problem());
        let changes = run.unsaved_summary();
        words.push(format!("{closing} loses these changes:"));
        words.extend(changes.iter().take(3).cloned());
        if changes.len() > 3 {
            words.push(format!("and {} more", changes.len() - 3));
        }
    } else if conflict.is_some() {
        if loss.is_none() {
            words.extend(run.conflict_advice(block.is_some()).map(str::to_owned));
        }
    } else if stranded.is_empty() {
        words.push(run.close_note(root.app.run_has_pending_forms()).to_owned());
    } else {
        words.push(format!(
            "Changes for {} were not sent to D&D Beyond. The saved fight keeps HP, death saves and conditions for the next sync.",
            stranded.join(", ")
        ));
    }
    if loses_draft {
        words.push(format!(
            "Splat could not save this fight’s draft. {closing} loses the unfinished {}.",
            run.draft_fields()
        ));
    }
    if let Some(warning) = &loss {
        words.push(warning.clone());
        if block.is_none() {
            words.push("Finish sync before closing to keep these changes.".into());
        }
    }
    let connect = signed_out.then(|| {
        kit::Button::secondary("run-close-connect", "Connect D&D Beyond").on_click(on_run(
            cx,
            |run| {
                run.page.wants_sign_in = true;
                run.dismiss_dialog();
            },
        ))
    });
    let review = conflict.map(|_| {
        kit::Button::secondary("run-close-review", "Review conflict").on_click(kit::clicked(
            cx,
            |root| {
                super::review_conflict(root, None);
                if let Some(run) = root.app.encounters.run_mut() {
                    run.dismiss_dialog();
                }
            },
        ))
    });
    let mut dialog = kit::Dialog::new("run-close-dialog", title)
        .on_escape(on_run_plain(cx, Run::dismiss_dialog))
        .children(words.into_iter().map(kit::body_text));
    if connect.is_some() || review.is_some() {
        let recovery = kit::flex_row().gap(theme::S);
        dialog = dialog
            .child(kit::gap(theme::S))
            .child(recovery.children(connect).children(review));
    }
    dialog = dialog.children(block.clone().map(kit::secondary_text));
    let loses = loss.is_some() || loses_draft;
    if not_saved || loses {
        let act = if not_saved {
            |_: &mut Run| true
        } else {
            Run::close_run
        };
        dialog = dialog.action(
            kit::Button::destructive("run-close-lose", format!("{verb} and lose changes"))
                .blocked(block.clone())
                .on_click(close(act, true, cx)),
        );
    }
    dialog = dialog.action(
        kit::Button::secondary("run-close-keep", crate::encounters::BACK_TO_FIGHT).on_click(
            on_run(cx, move |run| {
                run.dismiss_dialog();
                if loses_draft {
                    run.review_draft();
                }
            }),
        ),
    );
    if not_saved {
        let label = if loses {
            "Save as a new file".to_owned()
        } else {
            format!("Save as a new file and {now}")
        };
        let act = if loses {
            |run: &mut Run| {
                if run.save_as_new_run().is_ok() {
                    run.dismiss_dialog();
                }
                false
            }
        } else {
            |run: &mut Run| run.save_as_new_run().is_ok() && run.close_run()
        };
        dialog = dialog.action(
            kit::Button::primary("run-close-save-new", label)
                .blocked(block)
                .on_click(close(act, false, cx)),
        );
    } else if !loses {
        dialog = dialog.action(
            kit::Button::secondary("run-close-now", format!("{verb} now"))
                .blocked(block)
                .on_click(close(Run::close_run, false, cx)),
        );
    }
    dialog.present(window, cx)
}

/// Close by `act`, then leave the page.
fn close(
    act: fn(&mut Run) -> bool,
    discard: bool,
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + use<> + 'static {
    let root = cx.entity();
    move |_, _, cx| {
        root.update(cx, |root, cx| {
            if root.app.with_run_file(act).unwrap_or(false) {
                super::closed(root, discard, cx);
            }
            cx.notify();
        });
    }
}
