//! A read-only destination when a local draft has no editor. Only the
//! supplying owner can retire the reviewed version or put it back.
use super::{SplatRoot, kit, links, pages::States};
use crate::Splat;
use crate::design::{
    self,
    outcome::{KeptOutcome, Notice, PaneFrame, UndoStep, Verb, discarded_draft},
};
use gpui::{AnyElement, Context, ParentElement, SharedString, Window};
use std::rc::Rc;
use uuid::Uuid;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum DraftId {
    Import(String),
    EntryName(links::NameKey),
    Npc(links::Host),
    Journey(String),
    Thread(Uuid, Uuid),
    Screen(String),
    Library(String),
}

#[derive(Clone, Eq, PartialEq)]
struct Owner(Option<Uuid>, DraftId);
design::results::result_scope!(Owner, 0: Option<Uuid>);

impl Owner {
    fn current(&self, active: Option<Uuid>) -> bool {
        self.0 == active || matches!(self.1, DraftId::Import(_))
    }
}

type Live = dyn Fn(&Splat, &States) -> bool;
type Restore = dyn Fn(&mut Splat, &mut States) -> bool;

pub(super) struct DiscardedDraft {
    live: Box<Live>,
    undo: Box<Restore>,
}

impl DiscardedDraft {
    pub(crate) fn new(
        live: impl Fn(&Splat, &States) -> bool + 'static,
        undo: impl Fn(&mut Splat, &mut States) -> bool + 'static,
    ) -> Self {
        Self {
            live: Box::new(live),
            undo: Box::new(undo),
        }
    }
}

struct ResultLine {
    owner: Owner,
    label: String,
    action: DiscardedDraft,
}

impl design::results::Kept for ResultLine {
    type Owner = Owner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Owner {
        self.owner.clone()
    }
}

type Discard = dyn Fn(&mut SplatRoot) -> Option<DiscardedDraft>;

struct Review {
    opening: design::memo::Revision,
    owner: Owner,
    label: String,
    reason: String,
    words: SharedString,
    discard: Box<Discard>,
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
    discarded: design::Results<Owner, ResultLine>,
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
        // Imports live in the global draft file even with a campaign open.
        let campaign = match id {
            DraftId::Import(_) => None,
            _ => self.app.campaigns.active_id(),
        };
        self.draft_review.refusal = None;
        self.draft_review.view = View::Reading(
            Rc::new(Review {
                opening: design::memo::Revised::new(()).revision(),
                owner: Owner(campaign, id),
                label,
                reason,
                words: words.into(),
                discard: Box::new(discard),
            }),
            None,
        );
    }

    fn discarded_in<'a>(
        &'a self,
        active: &'a Option<Uuid>,
    ) -> impl Iterator<Item = design::results::Shown<'a, ResultLine>> {
        let results = &self.draft_review.discarded;
        results
            .newest_first(active)
            .chain(
                results
                    .newest_first(&None)
                    .filter(move |line| active.is_some() && line.value().owner.current(*active)),
            )
            .filter(|line| (line.value().action.live)(&self.app, &self.pages))
    }

    pub(super) fn has_discarded_drafts(&self) -> bool {
        self.discarded_in(&self.app.campaigns.active_id())
            .next()
            .is_some()
    }

    /// A later edit ends the old Undo, even if that edit is then cleared.
    pub(super) fn expire_draft_results(&mut self) {
        let active = self.app.campaigns.active_id();
        self.draft_review.discarded.end_unreachable(|line| {
            !line.owner.current(active) || (line.action.live)(&self.app, &self.pages)
        });
    }

    pub(super) fn show_discarded_drafts(&mut self) {
        self.draft_review.refusal = None;
        self.draft_review.view = View::Results;
    }

    fn discard_review(&mut self, seen: &Review) {
        if !matches!(&self.draft_review.view, View::Reading(now, _) if now.opening == seen.opening)
        {
            return;
        }
        if seen.owner.current(self.app.campaigns.active_id())
            && let Some(action) = (seen.discard)(self)
        {
            self.draft_review.discarded.record(ResultLine {
                owner: seen.owner.clone(),
                label: seen.label.clone(),
                action,
            });
            self.show_discarded_drafts();
            self.checkpoint();
        } else {
            self.draft_review.refusal = Some(
                "The draft or its source changed. Close this review and open the draft again.",
            );
        }
    }

    fn restore_review(&mut self, ticket: design::results::Ticket) {
        let result = self.draft_review.discarded.undo_by(ticket, |line| {
            (line.owner.current(self.app.campaigns.active_id())
                && (line.action.live)(&self.app, &self.pages)
                && (line.action.undo)(&mut self.app, &mut self.pages))
            .then_some(())
            .ok_or(())
        });
        if result.is_ok() {
            self.draft_review.view = View::Closed;
            self.checkpoint();
        } else {
            self.draft_review.refusal = Some("The draft changed. Splat could not restore it.");
        }
    }

    pub(super) fn review_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let close = |root: &mut Self| root.draft_review.view = View::Closed;
        let dialog = kit::Dialog::new(
            "draft-review",
            match self.draft_review.view {
                View::Closed => return None,
                View::Reading(..) => "Review draft",
                View::Results => "Discarded drafts",
            },
        )
        .action(
            kit::Button::secondary("close-draft-review", "Close").on_click(kit::clicked(cx, close)),
        )
        .on_escape(kit::on_act(cx, close))
        .children(self.draft_review.refusal.map(kit::help));
        let dialog = match &self.draft_review.view {
            View::Closed => return None,
            View::Reading(review, receipt) => {
                let seen = review.clone();
                let opening = review.opening;
                let copy = if matches!(review.owner.1, DraftId::EntryName(_)) {
                    "Copy name"
                } else {
                    "Copy draft"
                };
                dialog
                    .child(kit::body_text(review.label.clone()))
                    .child(kit::help(review.reason.clone()))
                    .child(kit::body_text(review.words.clone()))
                    .action(
                        kit::Button::primary("copy-reviewed-draft", copy)
                            .copied(receipt.as_ref().and_then(kit::Copied::owner).is_some())
                            .on_click(cx.listener(move |root, _, window, cx| {
                                if let View::Reading(review, receipt) = &mut root.draft_review.view
                                    && review.opening == opening
                                    && review.owner.current(root.app.campaigns.active_id())
                                {
                                    *receipt = Some(kit::Copied::write(
                                        (),
                                        review.words.to_string(),
                                        window,
                                        cx,
                                    ));
                                }
                            })),
                    )
                    .action(
                        kit::Button::destructive("discard-reviewed-draft", "Discard draft")
                            .on_click(kit::clicked(cx, move |root| root.discard_review(&seen))),
                    )
            }
            View::Results => {
                let frame = PaneFrame::new();
                let lines = self
                    .discarded_in(&self.app.campaigns.active_id())
                    .map(|line| {
                        line.outcome(&frame, |result| {
                            KeptOutcome::Notice(
                                Notice::new(discarded_draft(&result.label)),
                                UndoStep::of(Verb::Discard, result.label.clone()).pressed_as(()),
                            )
                        })
                        .into_plain()
                    })
                    .collect();
                let scope = kit::UndoScope::new("discarded-drafts");
                dialog.child(scope.surface(kit::v_flex().children(kit::messages::lines(
                    "discarded-draft-results",
                    &scope,
                    lines,
                    kit::messages::handler(cx, |root, press, _, cx| {
                        if let Some(ticket) = press.ticket {
                            root.restore_review(ticket);
                        }
                        cx.notify();
                    }),
                ))))
            }
        };
        Some(dialog.present(window, cx))
    }
}
