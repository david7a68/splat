//! The close prompt: what closing would lose, by name, and the ways on.
use super::{SplatRoot, kit, theme};
use crate::design::memo::Revision;
use crate::unsaved::{CloseWork, Effect, Lines, resume};
use crate::{CloseState, Page, PageTab, SettingsTab, Splat};
use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use std::rc::Rc;
use uuid::Uuid;

/// What one opening of the prompt showed. An answer counts only while all of it still holds.
#[derive(Clone, PartialEq)]
pub(crate) struct CloseReview {
    opening: Revision,
    campaign: Option<Uuid>,
    items: Lines,
    saved_party: bool,
}

impl CloseReview {
    pub(crate) fn read(app: &Splat) -> Option<Self> {
        let CloseState::Prompt(opening) = app.close_state else {
            return None;
        };
        let items = app.unsaved_items();
        Some(Self {
            opening,
            campaign: app.campaigns.active_id(),
            saved_party: app.recovery.campaign_saved()
                && items.iter().any(|(_, work)| work.effect == Effect::Sheet),
            items,
        })
    }

    fn current(&self, app: &Splat) -> bool {
        !self.items.is_empty() && Self::read(app).as_ref() == Some(self)
    }

    fn any(&self, test: impl Fn(Effect) -> bool) -> bool {
        self.items.iter().any(|(_, work)| test(work.effect))
    }

    fn loses(&self) -> bool {
        let mut items = self.items.iter();
        items.any(|(_, work)| work.loses_on_close(self.saved_party))
    }

    /// The first item at risk, else the first item.
    fn first(&self) -> Option<&CloseWork> {
        let mut works = self.items.iter().map(|(_, work)| work);
        works
            .clone()
            .find(|work| work.loses_on_close(self.saved_party))
            .or_else(|| works.next())
    }

    /// The answer to close while Apply runs waits for it, then counts once.
    pub fn finish_wait(root: &mut SplatRoot) -> bool {
        let CloseState::AfterApply(saved) = &mut root.app.close_state else {
            return false;
        };
        let Some(review) = saved.take() else {
            root.app.close_state = CloseState::Open;
            return false;
        };
        root.app.close_state = CloseState::Prompt(review.opening);
        review.discard(root)
    }

    pub(crate) fn discard(&self, root: &mut SplatRoot) -> bool {
        root.checkpoint_for_close();
        let app = &mut root.app;
        let current = self.current(app);
        if current && app.campaign_content.applying() {
            app.close_state = CloseState::AfterApply(Some(Box::new(self.clone())));
            return false;
        }
        current
    }

    /// The items as lines, each with its way back. Neighbours with one remedy stand under it.
    fn lines(&self) -> Vec<(String, Option<&CloseWork>)> {
        let mut lines = Vec::new();
        let same = |a: &(_, CloseWork), b: &(_, CloseWork)| {
            a.1.remedy.is_some() && a.1.remedy == b.1.remedy
        };
        for rows in self.items.chunk_by(same) {
            let remedy = rows[0].1.remedy.as_deref();
            let shared = remedy.filter(|_| rows.len() > 1);
            lines.extend(shared.map(|remedy| (remedy.to_owned(), None)));
            for (line, work) in rows {
                let line = match remedy.filter(|_| shared.is_none()) {
                    Some(remedy) => format!("{line} {remedy}"),
                    None => line.clone(),
                };
                let links = self.items.len() > 1 && work.effect == Effect::Edit;
                lines.push((line, links.then_some(work)));
            }
        }
        lines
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
    let app = &mut root.app;
    let Some(shown) = CloseReview::read(app).map(Rc::new) else {
        return div().into_any_element();
    };
    let Some(first) = shown.first().cloned() else {
        app.close_state = CloseState::Open;
        if let Some(origin) = close_origin(window, cx) {
            window.focus(&origin, cx);
        }
        // GPUI drops a notify from inside a draw.
        kit::refresh_next_frame(window);
        return div().into_any_element();
    };
    let loses = shown.loses();
    let run = app.encounters.run();
    let conflict = run.and_then(|run| run.strip().conflict);
    let sync = shown.any(|effect| matches!(effect, Effect::Sync { .. }));
    let sheets = shown.any(|effect| effect == Effect::Sheet);
    let run_only = shown.items.len() == 1 && first.effect == Effect::Run;
    let can_save = shown.items.iter().all(|(_, work)| work.can_save(app));
    let title = match &conflict {
        Some(name) if sync => format!("{name} has a sync conflict"),
        _ if loses => "Unsaved changes".to_owned(),
        _ => "Before you close".to_owned(),
    };
    let mut dialog = kit::Dialog::new("unsaved-on-close", title);
    if can_save {
        dialog = dialog.wide(theme::FORM_WIDTH + theme::XXL * 4.);
    }
    // An answer counts only while the prompt still says what the DM read.
    let stay = cancel_close(window, cx);
    let answer = |act: Answer, work: &CloseWork| {
        let (shown, work) = (shown.clone(), work.clone());
        cx.listener(move |root, _: &gpui::ClickEvent, window, cx| {
            if shown.current(&root.app) {
                act(root, &work, window, cx);
            }
            cx.notify();
        })
    };
    let go = |work| {
        answer(
            |root, work, _, _| leave_for(root, |root| resume(root, work)),
            work,
        )
    };
    for (at, (line, work)) in shown.lines().into_iter().enumerate() {
        dialog = match work {
            Some(work) => {
                let link = kit::Link::new(format!("close-editor-{at}"), line);
                dialog.child(link.wrap().on_click(go(work)))
            }
            None => dialog.child(kit::body_text(line)),
        };
    }
    for saved in &root.close_saved {
        dialog = dialog.child(kit::secondary_text(format!("Saved “{saved}”.")));
    }
    if app.recovery.failed() {
        let copied = root.copied_draft.as_ref();
        dialog = dialog.child(super::recovery::fault_details(app, copied, cx));
    }
    if shown.saved_party {
        dialog = dialog.child(kit::secondary_text(
            "Splat keeps unsent sheet changes on this computer and asks before sending them when you return.",
        ));
    }
    let failure = run
        .filter(|_| run_only)
        .and_then(|run| run.copy_failure.clone());
    dialog = dialog.children(failure.map(kit::body_text));
    let connect = ((sync || sheets) && app.settings.signed_out()).then(|| {
        kit::Button::secondary("close-connect", "Open Settings").on_click(kit::clicked(
            cx,
            |root| {
                leave_for(root, |root| {
                    root.app.open_tab(PageTab::Settings(SettingsTab::default()));
                    root.app.settings.focus_sign_in();
                })
            },
        ))
    });
    let review = (sync && conflict.is_some()).then(|| {
        kit::Button::secondary("close-review", "Review conflict").on_click(kit::clicked(
            cx,
            |root| {
                leave_for(root, |root| {
                    super::pages::run::review_conflict(root, None);
                    root.app.lookup.open = false;
                    root.app.sessions.notes_open = false;
                    root.app.page = Page::Run;
                })
            },
        ))
    });
    if connect.is_some() || review.is_some() {
        let row = kit::flex_row().gap(theme::S).pt(theme::S);
        dialog = dialog.child(row.children(connect).children(review));
    }
    let escape = stay.clone();
    dialog = dialog.on_escape(move |window, cx| escape(window, cx));
    let edit = kit::Button::secondary("close-keep", "Keep editing");
    let (stay_label, go_on) = match (first.effect, first.place) {
        (Effect::Edit, Some(place)) => {
            let what = match shown.items.len() {
                1 => place.to_owned(),
                _ => format!("the first item at risk in {place}"),
            };
            dialog = dialog.child(kit::secondary_text(format!(
                "Keep editing opens {what}. Press Escape to stay here."
            )));
            (
                Some("Stay here"),
                Some(edit.name(format!("Keep editing in {place}"))),
            )
        }
        (Effect::Sheet, _) => {
            let review = kit::Button::secondary("close-keep", "Review sheet changes");
            (None, Some(review))
        }
        (Effect::Run | Effect::Sync { .. }, _) => (
            None,
            Some(kit::Button::secondary("close-keep", "Keep running")),
        ),
        (Effect::Job, _) if app.sessions.recording() => (Some("Keep recording"), None),
        (Effect::Job, _) => (Some("Keep processing"), None),
        _ => (Some("Stay open"), None),
    };
    if let Some(label) = stay_label {
        let button = kit::Button::secondary("close-stay", label);
        dialog = dialog.action(button.on_click(move |_, window, cx| stay(window, cx)));
    }
    if let Some(button) = go_on {
        dialog = dialog.action(button.on_click(go(&first)));
    }
    if run_only {
        let save = kit::Button::primary("close-save-new", "Save as a new file and close");
        dialog = dialog.action(save.on_click(answer(save_run_and_close, &first)));
    } else if can_save {
        let save = kit::Button::primary("close-save", "Save and close");
        dialog = dialog.action(save.on_click(answer(save_and_close, &first)));
    }
    let close = if loses {
        kit::Button::destructive("close-discard", "Close and lose changes")
    } else if shown.any(|effect| effect == Effect::Job) {
        kit::Button::secondary("close-discard", "Stop and close")
    } else {
        kit::Button::secondary("close-discard", "Close now")
    };
    dialog = dialog.action(close.on_click(cx.listener(move |root, _, window, cx| {
        if shown.discard(root) {
            window.remove_window();
        } else {
            root.ctx.request_repaint();
            cx.notify();
        }
    })));
    dialog.present(window, cx)
}

type Answer = fn(&mut SplatRoot, &CloseWork, &mut Window, &mut Context<SplatRoot>);

fn leave_for(root: &mut SplatRoot, go: impl FnOnce(&mut SplatRoot)) {
    root.app.close_state = CloseState::Open;
    go(root);
}

fn save_and_close(
    root: &mut SplatRoot,
    _: &CloseWork,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.campaign_content.applying() {
        return;
    }
    if !root.app.save_for_close(&mut root.close_saved) {
        root.checkpoint();
    } else if root.should_close(window, cx) {
        window.remove_window();
    }
}

fn save_run_and_close(
    root: &mut SplatRoot,
    _: &CloseWork,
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
