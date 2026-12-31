//! The close prompt: what closing would lose, by name, and the ways on.
use super::{SplatRoot, kit, theme};
use crate::CloseState;
use crate::unsaved::{Kind, Work};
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
        if same && self.app.writes_campaign() {
            self.app.close_state = CloseState::AfterApply(shown.to_vec());
            return false;
        }
        same
    }
}

/// What had the keyboard before the prompt. It lasts through a retry and the wait for Apply.
fn close_origin(window: &mut Window, cx: &mut Context<SplatRoot>) -> Option<gpui::FocusHandle> {
    let origin = window.use_keyed_state("close-origin", cx, |window, cx| {
        kit::pane_step::holder(window, cx)
    });
    origin.read(cx).clone()
}

/// Keeps the window open, with the keyboard where it was.
fn stay(window: &mut Window, cx: &mut Context<SplatRoot>) -> kit::OnAct {
    let origin = close_origin(window, cx);
    Rc::new(kit::on_window_act(cx, move |root, window, cx| {
        root.app.close_state = CloseState::Open;
        if let Some(origin) = &origin {
            window.focus(origin, cx);
        }
        cx.notify();
    }))
}

pub fn waiting_for_files(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = "Splat is writing campaign files. It will stay open if a write fails.";
    let title = match root.app.campaign_content.applying() {
        true => "Closing after Apply",
        false => "Closing after the save",
    };
    waiting("closing-after-apply", title, words, window, cx)
}

pub fn waiting_for_keys(window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let words = "Your password manager is taking the API key. Splat will stay open if it does not.";
    waiting(
        "closing-after-keys",
        "Closing after the save",
        words,
        window,
        cx,
    )
}

fn waiting(
    id: &'static str,
    title: &'static str,
    words: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let (stay, escape) = (stay(window, cx), stay(window, cx));
    let open = kit::Button::secondary("stay-open", "Stay open");
    kit::Dialog::new(id, title)
        .child(kit::body_text(words))
        .on_escape(move |window, cx| escape(window, cx))
        .action(open.on_click(move |_, window, cx| stay(window, cx)))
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
    let title = match loses {
        true => "Unsaved changes",
        false => "Before you close",
    };
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if can_save {
        dialog = dialog.wide(theme::FORM_WIDTH + theme::XXL * 4.);
    }
    let (stay, escape) = (stay(window, cx), stay(window, cx));
    dialog = dialog.on_escape(move |window, cx| escape(window, cx));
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
        answer(Box::new(move |root, _, window, cx| {
            root.app.close_state = CloseState::Open;
            work.open(root, window, cx);
        }))
    };
    let back = kit::Button::secondary("close-stay", "Go back");
    dialog = dialog.action(match first.kind == Kind::Edit && !first.place.is_empty() {
        true => {
            let to = format!("Go back to {} in {}", first.name, first.place);
            back.name(to).on_click(leave(&first))
        }
        false => back.on_click(move |_, window, cx| stay(window, cx)),
    });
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
        dialog = if let Some(review) = &work.review {
            let link = kit::Link::new(format!("close-editor-{at}"), review.clone());
            dialog
                .child(kit::body_text(line))
                .child(link.wrap().on_click(leave(work)))
        } else if work.place.is_empty() {
            dialog.child(kit::body_text(line))
        } else {
            let link = kit::Link::object(format!("close-editor-{at}"), line, None);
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
    dialog = dialog.children(failure.map(kit::body_text));
    if run_only {
        let save = kit::Button::primary("close-save-new", "Save as a new file and close");
        dialog = dialog.action(save.on_click(answer(Box::new(save_run_and_close))));
    } else if can_save {
        let save = kit::Button::primary("close-save", "Save and close");
        dialog = dialog.action(save.on_click(answer(Box::new(save_and_close))));
    }
    let close = if loses {
        kit::Button::destructive("close-discard", "Close without saving")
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
    if root.app.writes_campaign() {
        return;
    }
    let keys = root.app.processing.unsaved_keys();
    if !root.app.save_for_close(shown) {
        root.checkpoint();
        let left = root.unsaved_items();
        let gone = |work: &&Work| left.iter().all(|other| other.key != work.key);
        if let CloseState::Prompt(saved) = &mut root.app.close_state {
            saved.extend(shown.iter().filter(gone).map(|work| work.name.clone()));
        }
    } else if root.app.processing.changing_keys() {
        let works = shown
            .iter()
            .filter(|work| work.key != crate::unsaved::API_KEY);
        let works = works.map(|work| work.name.clone());
        root.app.close_state = CloseState::AfterKeys(works.chain(keys).collect());
        root.ctx.request_repaint();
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
    if root.app.writes_campaign() {
        return;
    }
    // The dialog shows why a copy failed.
    if let Some(Ok(())) = root.app.with_run_file(|run| run.save_as_new_run()) {
        // The copy has a new id and file: remember both before the window goes.
        root.checkpoint();
        root.remember(cx);
        if !root.app.recovery.failed() && root.should_close(window, cx) {
            window.remove_window();
        }
    }
}
