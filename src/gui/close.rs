//! The close prompt (`Splat::close_prompt`): what closing would lose, by name, and the ways on.
//! Its words and choices: the title and actions depend on whether only a
//! recording or processing runs, only the run could not be saved, or only sync has not finished.
use super::{SplatRoot, kit, theme};
use crate::gui::kit::flex_row;
use crate::{CloseState, Page, SettingsTab};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use theme::S;

use crate::unsaved::{ClosePlan, Keep, Save, resume};
/// Keep the original focus through retries and the move from Apply to the close prompt.
/// The handle goes away with this window's prompt.
fn close_origin(window: &mut Window, cx: &mut Context<SplatRoot>) -> Option<gpui::FocusHandle> {
    window
        .use_keyed_state("close-origin", cx, |window, cx| window.focused(cx))
        .read(cx)
        .clone()
}

fn cancel_close(window: &mut Window, cx: &mut Context<SplatRoot>) -> kit::OnAct {
    let origin = close_origin(window, cx);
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
    let Some(shown) = crate::unsaved::CloseReview::read(app).map(std::rc::Rc::new) else {
        return div().into_any_element();
    };
    let count = shown.len();
    // Sync finished, or a draft was saved, while the prompt was open.
    let Some(ClosePlan {
        title,
        keep,
        first,
        discard_label,
        advice,
        lines,
        review,
        connect,
        loses,
        failure,
        save,
    }) = shown.plan(app)
    else {
        app.close_state = CloseState::Open;
        if let Some(origin) = close_origin(window, cx) {
            window.focus(&origin, cx);
        }
        // The rest of the window was drawn for an open prompt: draw it again. GPUI drops a
        // `notify` asked for while it draws; a next-frame callback it keeps.
        crate::gui::kit::refresh_next_frame(window);
        return div().into_any_element();
    };
    let can_save = matches!(save, Save::Edits);
    let only_run_unsaved = matches!(save, Save::Copy);
    let can_keep = shown.can_keep(app);
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if can_save || can_keep {
        let space = if can_save && can_keep { 8. } else { 4. };
        dialog = dialog.wide(theme::FORM_WIDTH + theme::XXL * space);
    }
    for (at, (line, work)) in lines.into_iter().enumerate() {
        if let Some(work) = work {
            let reviewed = shown.clone();
            dialog = dialog.child(
                kit::Link::new(format!("close-editor-{at}"), line)
                    .wrap()
                    .on_click(cx.listener(move |root, _, _, cx| {
                        if reviewed.current(&root.app) {
                            root.app.close_state = CloseState::Open;
                            resume(root, &work);
                        }
                        cx.notify();
                    })),
            );
        } else {
            dialog = dialog.child(kit::body_text(line));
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
    if let Some(failure) = failure {
        dialog = dialog.child(kit::body_text(failure));
    }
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
        if discard.discard(root) {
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
                resume(root, &first);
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
            let next = if count == 1 {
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
    if can_keep {
        let reviewed = shown.clone();
        let label = if count == 1 {
            "Keep draft and close"
        } else {
            "Keep drafts and close"
        };
        dialog = dialog.action(
            kit::Button::secondary("close-later", label)
                .hint("Keep a local copy for next time. Leave the campaign files as they are.")
                .on_click(cx.listener(move |root, _, window, cx| {
                    if reviewed.keep(root) {
                        window.remove_window();
                    } else {
                        cx.notify();
                    }
                })),
        );
    }
    if only_run_unsaved {
        dialog = dialog.action(
            kit::Button::primary("close-save-new", "Save as a new file and close").on_click(
                cx.listener(move |root, _, window, cx| {
                    if root.app.campaign_content.applying() || !shown.current(&root.app) {
                        cx.notify();
                        return;
                    }
                    let saved = root.app.with_run_file(|run| run.save_as_new_run());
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
                    let saved = root.app.save_for_close(&mut root.close_saved);
                    if saved {
                        if root.should_close(window, cx) {
                            window.remove_window();
                        }
                    } else {
                        root.checkpoint();
                    }
                    cx.notify();
                },
            )),
        );
    }
    if loses {
        dialog =
            dialog.action(kit::Button::destructive("close-discard", discard_label).on_click(close));
    } else if !only_run_unsaved && !can_save {
        dialog =
            dialog.action(kit::Button::secondary("close-discard", discard_label).on_click(close));
    }
    dialog.present(window, cx)
}
