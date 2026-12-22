//! A read-only view of a draft that no editor can open: copy it, or discard it with an Undo.
use super::{SplatRoot, kit};
use crate::design::Acts;
use gpui::{AnyElement, Context, ParentElement, SharedString, Window};
use std::rc::Rc;
use uuid::Uuid;

/// Puts a discarded draft back. False when another draft has its place.
type Undo = Box<dyn Fn(&mut SplatRoot) -> bool>;
type Discard = Box<dyn Fn(&mut SplatRoot) -> Option<Undo>>;

struct Review {
    campaign: Option<Uuid>,
    id: String,
    label: String,
    reason: &'static str,
    words: SharedString,
    discard: Discard,
}

#[derive(Default)]
enum View {
    #[default]
    Closed,
    Reading(Rc<Review>, Option<kit::Copied<()>>),
    Results,
}

#[derive(Default)]
pub(super) struct State {
    view: View,
    acts: Acts<SplatRoot>,
    refused: bool,
}

/// Starts the object of each act, so a campaign shows its own.
fn owner(campaign: Option<Uuid>) -> String {
    format!("{campaign:?} ")
}

impl SplatRoot {
    pub(crate) fn review_draft(
        &mut self,
        id: String,
        label: String,
        reason: &'static str,
        words: String,
        discard: impl Fn(&mut Self) -> Option<Undo> + 'static,
    ) {
        let review = Review {
            campaign: self.app.campaigns.active_id(),
            id,
            label,
            reason,
            words: words.into(),
            discard: Box::new(discard),
        };
        self.show_review(View::Reading(Rc::new(review), None));
    }

    pub(super) fn has_discarded_drafts(&self) -> bool {
        let owner = owner(self.app.campaigns.active_id());
        let mut acts = self.draft_review.acts.newest_first();
        acts.any(|act| act.object.starts_with(&owner))
    }

    pub(super) fn show_discarded_drafts(&mut self) {
        self.show_review(View::Results);
    }

    fn show_review(&mut self, view: View) {
        self.draft_review.refused = false;
        self.draft_review.view = view;
    }

    fn discard_review(&mut self, seen: &Review) {
        let same = seen.campaign == self.app.campaigns.active_id();
        let Some(undo) = same.then(|| (seen.discard)(self)).flatten() else {
            self.draft_review.refused = true;
            return;
        };
        self.draft_review.acts.done(
            owner(seen.campaign) + &seen.id,
            format!("Discarded the draft of “{}”.", seen.label),
            format!("Undo discard of {}", seen.label),
            move |root| {
                if !undo(root) {
                    return Err("The draft changed. Splat could not restore it.".to_owned());
                }
                root.show_review(View::Closed);
                root.checkpoint();
                Ok(())
            },
        );
        self.show_discarded_drafts();
        self.checkpoint();
    }

    pub(super) fn review_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.draft_review;
        let title = match state.view {
            View::Closed => return None,
            View::Reading(..) => "Review draft",
            View::Results => "Discarded drafts",
        };
        let close = |root: &mut Self| root.show_review(View::Closed);
        let done = kit::Button::secondary("close-draft-review", "Close");
        let refusal =
            "The draft or its source changed. Close this review and open the draft again.";
        let dialog = kit::Dialog::new("draft-review", title)
            .action(done.on_click(kit::clicked(cx, close)))
            .on_escape(kit::on_act(cx, close))
            .children(state.refused.then(|| kit::help(refusal)));
        let View::Reading(review, copied) = &state.view else {
            let owner = owner(self.app.campaigns.active_id());
            let acts = state.acts.newest_first();
            let acts = acts.filter(|act| act.object.starts_with(&owner));
            let scope = kit::UndoScope::new("discarded-drafts");
            let lines = kit::acts(
                "discarded-draft",
                &scope,
                acts,
                cx,
                |root| root,
                |root| &mut root.draft_review.acts,
            );
            let lines = kit::v_flex().children(lines);
            return Some(dialog.child(scope.surface(lines)).present(window, cx));
        };
        let copy = kit::Button::primary("copy-reviewed-draft", "Copy draft")
            .copied(copied.as_ref().and_then(kit::Copied::owner).is_some())
            .on_click(cx.listener(|root, _, window, cx| {
                if let View::Reading(review, copied) = &mut root.draft_review.view {
                    let words = review.words.to_string();
                    *copied = Some(kit::Copied::write((), words, window, cx));
                }
            }));
        let seen = review.clone();
        let discard = kit::Button::destructive("discard-reviewed-draft", "Discard draft")
            .on_click(kit::clicked(cx, move |root| root.discard_review(&seen)));
        let dialog = dialog
            .child(kit::body_text(review.label.clone()))
            .child(kit::help(review.reason))
            .child(kit::body_text(review.words.clone()))
            .action(copy)
            .action(discard);
        Some(dialog.present(window, cx))
    }
}
