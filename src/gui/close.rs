//! The close prompt: what closing would lose, by name, and the ways on.
use super::{SplatRoot, kit, theme};
use crate::unsaved::{Kind, Work};
use crate::{CloseState, Page};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Window, div};
use std::rc::Rc;

/// An answer to the prompt counts only while the prompt still says what the DM read.
fn current(root: &mut SplatRoot, shown: &[Work]) -> bool {
    !shown.is_empty() && root.unsaved_items() == shown
}

impl SplatRoot {
    /// The DM accepts to lose `shown`. While Apply runs, the answer waits for it.
    pub(super) fn close_and_lose(&mut self, shown: &[Work]) -> bool {
        self.checkpoint_for_close();
        let same = current(self, shown);
        if same && self.app.campaign_content.applying() {
            self.app.close_state = CloseState::AfterApply(shown.to_vec());
            return false;
        }
        same
    }
}

/// What had the keyboard before the prompt. It lasts through a retry and the wait for Apply.
fn close_origin(window: &mut Window, cx: &mut Context<SplatRoot>) -> Option<gpui::FocusHandle> {
    let origin = window.use_keyed_state("close-origin", cx, |window, cx| window.focused(cx));
    origin.read(cx).clone()
}

fn cancel_close(window: &mut Window, cx: &mut Context<SplatRoot>) -> kit::OnAct {
    let origin = close_origin(window, cx);
    Rc::new(kit::on_window_act(cx, move |root, window, cx| {
        root.app.close_state = CloseState::Open;
        if let Some(origin) = &origin {
            window.focus(origin, cx);
        }
        cx.notify();
    }))
}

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
    let shown: Rc<[Work]> = root.unsaved_items().into();
    let app = &mut root.app;
    let loses = shown.iter().any(|work| work.loses);
    let first = shown.iter().find(|work| work.loses).or(shown.first());
    let Some(first) = first.cloned() else {
        app.close_state = CloseState::Open;
        if let Some(origin) = close_origin(window, cx) {
            window.focus(&origin, cx);
        }
        // GPUI drops a notify from inside a draw.
        kit::refresh_next_frame(window);
        return div().into_any_element();
    };
    let run_only = shown.len() == 1 && first.kind == Kind::Run;
    let can_save = shown.iter().all(|work| work.can_save(app));
    let title = if loses {
        "Unsaved changes"
    } else {
        "Before you close"
    };
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if can_save {
        dialog = dialog.wide(theme::FORM_WIDTH + theme::XXL * 4.);
    }
    let stay = cancel_close(window, cx);
    let answer = |act: Answer| {
        let shown = shown.clone();
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            if current(root, &shown) {
                act(root, &shown, window, cx);
            }
            cx.notify();
        })
    };
    let leave = |work: &Work| {
        let work = work.clone();
        answer(Box::new(move |root, _, _, _| {
            root.app.close_state = CloseState::Open;
            work.open(root);
        }))
    };
    // Neighbours with one advice stand under it.
    let mut above = "";
    for (at, work) in shown.iter().enumerate() {
        let shared = |other: Option<&Work>| other.is_some_and(|other| other.advice == work.advice);
        let twin = at.checked_sub(1).and_then(|at| shown.get(at));
        let grouped = !work.advice.is_empty() && (shared(twin) || shared(shown.get(at + 1)));
        if grouped && above != work.advice {
            dialog = dialog.child(kit::body_text(work.advice.clone()));
        }
        above = if grouped { &work.advice } else { "" };
        let own = if grouped { "" } else { &work.advice };
        let line = format!("{} {own}", work.line).trim_end().to_owned();
        dialog = if work.place.is_empty() {
            dialog.child(kit::body_text(line))
        } else {
            let link = kit::Link::new(format!("close-editor-{at}"), line);
            dialog.child(link.wrap().on_click(leave(work)))
        };
    }
    let sheets = shown.iter().any(|work| work.kind == Kind::Sheet);
    if sheets && app.settings.account() == crate::settings::Account::SignedOut {
        let link = kit::Link::new("close-connect", "Connect to D&D Beyond in Settings");
        dialog = dialog.child(link.on_click(answer(Box::new(|root, _, _, _| {
            root.app.close_state = CloseState::Open;
            root.app.open_sign_in();
        }))));
    }
    if let CloseState::Prompt(saved) = &app.close_state {
        let saved = saved.iter();
        dialog = dialog.children(saved.map(|name| kit::secondary_text(format!("Saved “{name}”."))));
    }
    if app.recovery.failed() {
        let details = super::recovery::fault_details(app, root.copied.as_ref(), cx);
        dialog = dialog.child(details);
    }
    if app.party.unconfirmed() && app.recovery.campaign_saved() {
        dialog = dialog.child(kit::secondary_text(
            "Splat keeps unsent sheet changes on this computer and asks before sending them when you return.",
        ));
    }
    let run = app.encounters.run().filter(|_| run_only);
    let failure = run.and_then(|run| run.copy_failure.clone());
    let escape = stay.clone();
    dialog = dialog
        .children(failure.map(kit::body_text))
        .on_escape(move |window, cx| escape(window, cx))
        .action(
            kit::Button::secondary("close-stay", "Stay here")
                .on_click(move |_, window, cx| stay(window, cx)),
        );
    if first.kind == Kind::Edit && !first.place.is_empty() {
        let edit = kit::Button::secondary("close-keep", "Keep editing");
        let edit = edit.name(format!("Keep editing in {}", first.place));
        dialog = dialog.action(edit.on_click(leave(&first)));
    }
    if run_only {
        let save = kit::Button::primary("close-save-new", "Save as a new file and close");
        dialog = dialog.action(save.on_click(answer(Box::new(save_run_and_close))));
    } else if can_save {
        let save = kit::Button::primary("close-save", "Save and close");
        dialog = dialog.action(save.on_click(answer(Box::new(save_and_close))));
    }
    let close = if loses {
        kit::Button::destructive("close-discard", "Close and lose changes")
    } else if shown.iter().any(|work| work.kind == Kind::Job) {
        kit::Button::secondary("close-discard", "Stop and close")
    } else {
        kit::Button::secondary("close-discard", "Close now")
    };
    dialog = dialog.action(close.on_click(cx.listener(move |root, _, window, cx| {
        if root.close_and_lose(&shown) {
            window.remove_window();
        } else {
            root.ctx.request_repaint();
            cx.notify();
        }
    })));
    dialog.present(window, cx)
}

type Answer = Box<dyn Fn(&mut SplatRoot, &[Work], &mut Window, &mut Context<SplatRoot>)>;

fn save_and_close(
    root: &mut SplatRoot,
    shown: &[Work],
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.campaign_content.applying() {
        return;
    }
    if !root.app.save_for_close(shown) {
        root.checkpoint();
        let left = root.unsaved_items();
        let gone = |work: &&Work| left.iter().all(|other| other.key != work.key);
        if let CloseState::Prompt(saved) = &mut root.app.close_state {
            saved.extend(shown.iter().filter(gone).map(|work| work.name.clone()));
        }
    } else if root.should_close(window, cx) {
        window.remove_window();
    }
}

fn save_run_and_close(
    root: &mut SplatRoot,
    _: &[Work],
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.campaign_content.applying() {
        return;
    }
    match root.app.with_run_file(|run| run.save_as_new_run()) {
        Some(Ok(())) => {
            // The copy has a new id and file: remember both before the window goes.
            root.checkpoint();
            root.remember(cx);
            if !root.app.recovery.failed() && root.should_close(window, cx) {
                window.remove_window();
            }
        }
        Some(Err(_)) => {}
        None => {
            root.app.close_state = CloseState::Open;
            root.app.page = Page::Run;
        }
    }
}
