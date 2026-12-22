//! A read-only view of a draft that no editor can open: copy it, or discard it with an Undo.
use super::{SplatRoot, kit, links, pages::States};
use crate::Splat;
use crate::design::{Acts, memo};
use gpui::{AnyElement, Context, ParentElement, SharedString, Window};
use std::rc::Rc;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum DraftId {
    EntryName(links::NameKey),
    Npc(links::Host),
    Thread(Uuid, Uuid),
    Screen(String),
    Library(String),
}

type Live = Rc<dyn Fn(&Splat, &States) -> bool>;
type Restore = Box<dyn Fn(&mut Splat, &mut States) -> bool>;
type Discard = Box<dyn Fn(&mut SplatRoot) -> Option<DiscardedDraft>>;

/// What a discard leaves: whether its place is still free, and the way to put it back.
pub(super) struct DiscardedDraft {
    live: Live,
    undo: Restore,
}

impl DiscardedDraft {
    pub(crate) fn new(
        live: impl Fn(&Splat, &States) -> bool + 'static,
        undo: impl Fn(&mut Splat, &mut States) -> bool + 'static,
    ) -> Self {
        Self {
            live: Rc::new(live),
            undo: Box::new(undo),
        }
    }
}

struct Review {
    opening: memo::Revision,
    campaign: Option<Uuid>,
    id: DraftId,
    label: String,
    reason: String,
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

struct Discarded {
    campaign: Option<Uuid>,
    object: String,
    live: Live,
}

#[derive(Default)]
pub(super) struct State {
    view: View,
    acts: Acts<SplatRoot>,
    discarded: Vec<Discarded>,
    refusal: Option<&'static str>,
}

impl SplatRoot {
    pub(super) fn review_draft(
        &mut self,
        id: DraftId,
        label: String,
        reason: String,
        words: String,
        discard: impl Fn(&mut Self) -> Option<DiscardedDraft> + 'static,
    ) {
        self.draft_review.refusal = None;
        let review = Review {
            opening: memo::Revised::new(()).revision(),
            campaign: self.app.campaigns.active_id(),
            id,
            label,
            reason,
            words: words.into(),
            discard: Box::new(discard),
        };
        self.draft_review.view = View::Reading(Rc::new(review), None);
    }

    pub(super) fn has_discarded_drafts(&self) -> bool {
        let campaign = self.app.campaigns.active_id();
        let mut discarded = self.draft_review.discarded.iter();
        discarded.any(|draft| draft.campaign == campaign)
    }

    /// A later edit in the draft's place ends its Undo, even when that edit goes again.
    pub(super) fn expire_draft_results(&mut self) {
        let campaign = self.app.campaigns.active_id();
        let Self { app, pages, .. } = self;
        let State {
            acts, discarded, ..
        } = &mut self.draft_review;
        discarded.retain(|draft| {
            let live = draft.campaign != campaign || (draft.live)(app, pages);
            if !live {
                acts.changed(&draft.object);
            }
            live
        });
    }

    pub(super) fn show_discarded_drafts(&mut self) {
        self.draft_review.refusal = None;
        self.draft_review.view = View::Results;
    }

    fn discard_review(&mut self, seen: &Review) {
        let current =
            matches!(&self.draft_review.view, View::Reading(now, _) if now.opening == seen.opening);
        if !current {
            return;
        }
        let campaign = self.app.campaigns.active_id();
        let same = seen.campaign == campaign;
        let Some(DiscardedDraft { live, undo }) = same.then(|| (seen.discard)(self)).flatten()
        else {
            self.draft_review.refusal = Some(
                "The draft or its source changed. Close this review and open the draft again.",
            );
            return;
        };
        let object = format!("{campaign:?}{:?}", seen.id);
        let state = &mut self.draft_review;
        state.discarded.retain(|draft| draft.object != object);
        let (free, ended) = (live.clone(), object.clone());
        state.discarded.push(Discarded {
            campaign,
            object: object.clone(),
            live,
        });
        state.acts.done(
            object,
            format!("Discarded the draft of “{}”.", seen.label),
            format!("Undo discard of {}", seen.label),
            move |root| {
                if !free(&root.app, &root.pages) || !undo(&mut root.app, &mut root.pages) {
                    return Err("The draft changed. Splat could not restore it.".to_owned());
                }
                let state = &mut root.draft_review;
                state.discarded.retain(|draft| draft.object != ended);
                state.view = View::Closed;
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
        let close = |root: &mut Self| root.draft_review.view = View::Closed;
        let done = kit::Button::secondary("close-draft-review", "Close");
        let dialog = kit::Dialog::new("draft-review", title)
            .action(done.on_click(kit::clicked(cx, close)))
            .on_escape(kit::on_act(cx, close))
            .children(state.refusal.map(kit::help));
        let View::Reading(review, copied) = &state.view else {
            let campaign = self.app.campaigns.active_id();
            let acts = state.acts.newest_first().filter(|act| {
                let mut discarded = state.discarded.iter();
                discarded.any(|draft| draft.object == act.object && draft.campaign == campaign)
            });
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
        let copy = match review.id {
            DraftId::EntryName(_) => "Copy name",
            _ => "Copy draft",
        };
        let opening = review.opening;
        let copy = kit::Button::primary("copy-reviewed-draft", copy)
            .copied(copied.as_ref().and_then(kit::Copied::owner).is_some())
            .on_click(cx.listener(move |root, _, window, cx| {
                if let View::Reading(review, copied) = &mut root.draft_review.view
                    && review.opening == opening
                {
                    let words = review.words.to_string();
                    *copied = Some(kit::Copied::write((), words, window, cx));
                }
            }));
        let seen = review.clone();
        let discard = kit::Button::destructive("discard-reviewed-draft", "Discard draft")
            .on_click(kit::clicked(cx, move |root| root.discard_review(&seen)));
        let dialog = dialog
            .child(kit::body_text(review.label.clone()))
            .child(kit::help(review.reason.clone()))
            .child(kit::body_text(review.words.clone()))
            .action(copy)
            .action(discard);
        Some(dialog.present(window, cx))
    }
}
