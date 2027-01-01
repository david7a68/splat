//! The messages under each body, and the dialogs that close, end or stop the sync of a fight.
use super::{in_run, named, on_run, on_run_plain, on_value};
use crate::encounter_run::notes::{Fix, Link, Note};
use crate::encounter_run::{FocusTarget, PartySync, Run};
use crate::gui::{SplatRoot, icons, kit, theme};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Pixels, Styled, Window};
use splat_party::combat_sync::SyncState;
use theme::Density;

pub(super) fn close_button(run: &Run, cx: &mut Context<SplatRoot>) -> kit::Button {
    let button = if super::is_running(run) {
        kit::Button::quiet("run-pause", "Pause fight")
    } else if run.ended() {
        // The act that is left, beside the title.
        kit::Button::secondary("run-close", "Close fight").blocked(run.close_block())
    } else {
        kit::Button::quiet("run-close", "Close fight").blocked(run.close_block())
    };
    button
        .density(Density::Read)
        .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| request_close(root, cx)))
}

pub(super) fn request_close(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    let pending = root.app.run_has_pending_forms();
    let page = &mut root.app.encounters;
    if !page.review_close(pending, None) && page.run_mut().is_some_and(Run::request_close) {
        super::closed(root, false, cx);
    }
    cx.notify();
}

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
                    run.page.give_keyboard_back();
                }
            })),
    )
}

pub(super) fn roster_notes(run: &Run, width: Pixels, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    let narrow = width < super::header::NARROW;
    render_notes("run-messages", run.notes(), narrow, cx)
}

pub(super) fn notes(
    id: &'static str,
    notes: impl IntoIterator<Item = Note>,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    render_notes(id, notes, false, cx)
}

fn render_notes(
    id: &'static str,
    notes: impl IntoIterator<Item = Note>,
    narrow: bool,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let press = |fix: Fix| {
        kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.with_run_file(|run| run.fix(fix.clone()));
        })
    };
    notes
        .into_iter()
        .enumerate()
        .map(|(at, note)| {
            let reason = gpui::SharedString::from(note.words);
            let mut message = kit::Message::new(note.tone, reason.clone());
            match note.link {
                Some(Link::Folder(path)) => {
                    let link = named(format!("{id}-folder-{at}"));
                    message = message.action(kit::OpenFile::Folder(path).link(link));
                }
                Some(Link::ReviewSave { key, name, number }) => {
                    let label = format!("Review {name}’s save");
                    let review =
                        kit::Button::secondary("run-review-save", label).density(Density::Read);
                    message =
                        message.action(review.on_click(cx.listener(move |root, _, window, cx| {
                            let Some(run) = root.app.encounters.run_mut() else {
                                return;
                            };
                            run.page.keyboard_row = Some(key.clone());
                            run.page.scroll = true;
                            let full = crate::encounter_run::rolling::Share::Full;
                            let item = super::roster::ruling_id(&key, number, full);
                            kit::menu::open_item(
                                super::roster::row_menu_id(&key),
                                item,
                                window,
                                cx,
                            );
                            cx.notify();
                        })));
                }
                None => {}
            }
            for (n, (words, fix)) in note.choices.into_iter().enumerate() {
                // In a narrow roster, let the summaries wrap at the size of supporting facts.
                // Keep the actions and any error at their usual size.
                if narrow && matches!(fix, Fix::UseSheets | Fix::Unapplied(false)) {
                    message = message.small();
                }
                let id = named(format!("{id}-{at}-{n}"));
                if fix == Fix::Dismiss {
                    let close = kit::IconButton::new(id, icons::CLOSE, words);
                    message = message.dismiss(close.on_click(press(fix)));
                    continue;
                }
                if matches!(fix, Fix::Replace(_)) {
                    // Keep its keyboard target when a failed save adds a message ahead of it.
                    let replace = kit::Button::destructive("run-replace-file", words);
                    message = message.confirm_replace(
                        replace.density(Density::Read),
                        Some(reason.clone()),
                        press(fix),
                    );
                } else {
                    let button = match fix {
                        // Keep Apply, Put in Amount and Drop together over the narrow roster.
                        Fix::Unapplied(false) => kit::Button::destructive(id, words).compact(),
                        Fix::Unapplied(true) | Fix::Untargeted => {
                            kit::Button::secondary(id, words).compact()
                        }
                        _ => kit::Button::secondary(id, words),
                    };
                    let button = button.density(Density::Read);
                    message = message.action(button.on_click(press(fix)));
                }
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
    if let Some((lines, ends)) = run.dropping() {
        let drop = match lines.len() {
            1 => "Drop amount".to_owned(),
            count => format!("Drop {count} amounts"),
        };
        let dialog = kit::Dialog::new("run-drop-dialog", format!("{drop}?"))
            .child(kit::secondary_text("You cannot undo this."))
            .children(ends.map(kit::body_text))
            .children(lines.into_iter().map(kit::body_text))
            .on_escape(on_run_plain(cx, Run::dismiss_dialog))
            .action(
                kit::Button::secondary("run-keep-amounts", "Cancel")
                    .on_click(on_run(cx, Run::dismiss_dialog)),
            )
            .action(
                kit::Button::destructive("run-drop-amounts", drop)
                    .on_click(on_run(cx, Run::confirm_drop)),
            );
        return Some(dialog.present(window, cx));
    }
    Some(crate::gui::pages::party::sync_editor::stop_dialog(
        run.stopping()?,
        "Stop sync for this fight?",
        |root, stop| in_run(|run| run.answer_stop(stop))(root),
        window,
        cx,
    ))
}

fn end_dialog(run: &Run, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let field = kit::TextField::new(
        ("run-outcome", run.id().as_u128() as u64),
        run.outcome.as_str().to_owned(),
    )
    .name("Outcome")
    .focus_selected(run.page.focus == Some(FocusTarget::Outcome))
    .on_change(on_value(cx, |run, words: &str| {
        run.outcome = words.into();
    }))
    .on_enter(on_run_plain(cx, Run::confirm_end));
    kit::Dialog::new("run-end-dialog", "End fight?")
        .child(kit::secondary_text("Outcome (optional)"))
        .child(super::run_field(field))
        .children(run.unapplied_note().map(kit::body_text))
        .on_escape(on_run_plain(cx, Run::dismiss_dialog))
        .action(
            kit::Button::secondary("run-keep-playing", crate::encounters::BACK_TO_FIGHT)
                .on_click(on_run(cx, Run::dismiss_dialog)),
        )
        .action(
            kit::Button::primary("run-end-confirm", "End fight")
                .no_return()
                .on_click(on_run(cx, Run::confirm_end)),
        )
        .present(window, cx)
}

fn close_dialog(
    root: &SplatRoot,
    run: &Run,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (verb, closing) = if super::is_running(run) {
        ("Pause", "Pausing")
    } else {
        ("Close", "Closing")
    };
    let not_saved = run.save_problem();
    let loses_draft = super::loses_draft(root);
    let stranded = run.unsent_names();
    let loss = run.sync_loss();
    let block = run.close_block();
    let conflict = run.sync_name(SyncState::Conflict).is_some();
    let signed_out = run.sync_needs_sign_in() && (!stranded.is_empty() || loss.is_some());
    let unsent = !stranded.is_empty() || block.is_some() || loss.is_some() || conflict;
    let title = match &not_saved {
        Some(_) => "This fight is not saved".to_owned(),
        None if unsent => "Sync has not finished".to_owned(),
        None => format!("{verb} this fight?"),
    };
    let mut words: Vec<String> = Vec::new();
    let pending = root.app.run_has_pending_forms();
    let outside = root.app.encounters.closing_outside_folder(pending);
    if let Some(path) = outside {
        let name = &run.name;
        let path = root.app.encounters.saved_files().display_path(path);
        let action = if run.ended() {
            "see the results in History"
        } else {
            "resume this fight"
        };
        words.push(format!(
            "The run folder changed. {name} uses {path}. To {action}, save its original folder in Campaign."
        ));
    }
    if let Some(problem) = &not_saved {
        words.extend(run.copy_failure.clone());
        words.push(format!("{problem} {closing} loses {}.", run.unsaved_acts()));
    } else if !stranded.is_empty() {
        words.push(format!(
            "Changes for {} were not sent to D&D Beyond. The saved fight keeps HP, death saves and conditions for the next sync.",
            stranded.join(", ")
        ));
    } else if !unsent {
        words.push(run.close_note(pending).to_owned());
    }
    if loses_draft {
        words.push(format!(
            "Splat could not save this fight’s draft. {closing} loses the unfinished {}.",
            run.draft_fields()
        ));
    }
    words.extend(loss.clone());
    words.extend(block.map(str::to_owned));
    let away = |id, words, act: fn(&mut SplatRoot)| {
        kit::Button::secondary(id, words).on_click(kit::clicked(cx, move |root| {
            in_run(Run::dismiss_dialog)(root);
            act(root);
        }))
    };
    let connect = away("run-close-connect", "Connect D&D Beyond", |root| {
        root.app.open_sign_in();
    });
    let review = away("run-close-review", "Review conflict", |root| {
        super::review_conflict(root, None);
    });
    let recovery = [signed_out.then_some(connect), conflict.then_some(review)];
    let recovery: Vec<_> = recovery.into_iter().flatten().collect();
    let mut dialog = kit::Dialog::new("run-close-dialog", title)
        .on_escape(on_run_plain(cx, Run::dismiss_dialog))
        .children(words.into_iter().map(kit::body_text));
    if let Some(folder) = outside.and_then(|path| path.parent()) {
        dialog = dialog.child(kit::OpenFile::Folder(folder.to_owned()).link("run-pause-folder"));
    }
    if !recovery.is_empty() {
        dialog = dialog
            .child(kit::gap(theme::S))
            .child(kit::flex_row().gap(theme::S).children(recovery));
    }
    let not_saved = not_saved.is_some();
    let loses = loss.is_some() || loses_draft;
    let lose = (not_saved || loses).then(|| {
        kit::Button::destructive("run-close-lose", format!("{verb} and lose changes"))
            .blocked(block)
            .on_click(close(not_saved, true, outside, cx))
    });
    let keep = kit::Button::secondary("run-close-keep", crate::encounters::BACK_TO_FIGHT);
    let keep = keep.on_click(on_run(cx, move |run| {
        run.dismiss_dialog();
        if loses_draft {
            run.review_draft();
        }
    }));
    let last = if not_saved {
        let save = kit::Button::primary("run-close-save-new", run.save_fix());
        Some(save.on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.with_run_file(|run| run.fix(Fix::SaveAsNew));
        })))
    } else {
        let label = if outside.is_some() {
            format!("{verb} and edit run folder")
        } else {
            format!("{verb} now")
        };
        let button = kit::Button::secondary("run-close-now", label);
        (!loses).then(|| button.on_click(close(false, false, outside, cx)))
    };
    let last = last.map(|button| button.blocked(block));
    let actions = lose.into_iter().chain([keep]).chain(last);
    actions
        .fold(dialog, kit::Dialog::action)
        .present(window, cx)
}

fn close(
    unsaved: bool,
    discard: bool,
    outside: Option<&std::path::Path>,
    cx: &Context<SplatRoot>,
) -> super::OnClick {
    let reviewed = outside.map(std::path::Path::to_owned);
    Box::new(cx.listener(move |root: &mut SplatRoot, _, _, cx| {
        let pending = root.app.run_has_pending_forms();
        if root
            .app
            .encounters
            .review_close(pending, reviewed.as_deref())
        {
            cx.notify();
            return;
        }
        let outside = root
            .app
            .encounters
            .closing_outside_folder(pending)
            .is_some();
        let done = root
            .app
            .with_run_file(|run| run.close_run().is_ok() || unsaved);
        if done == Some(true) {
            super::closed(root, discard, cx);
            if outside
                && !root.app.encounters.has_run()
                && let Some(path) = &reviewed
            {
                root.app.encounters.suggest_run_folder(path);
                root.app.edit_run_folder();
            }
        }
        cx.notify();
    }))
}
