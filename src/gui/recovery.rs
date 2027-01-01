//! When the window writes local drafts: once a second, after a submit, and before it leaves.
use super::{SplatRoot, kit, theme};
use crate::state_context::Slot;
use gpui::{ParentElement, Styled};
use kit::v_flex;
use splat_design::frame_clock;
use std::time::Duration;

pub(super) const SUBMITTED: Slot<()> = Slot::new("checkpoint-after-action");

pub(super) fn fault_details(
    app: &crate::Splat,
    copied: Option<&kit::Copied<String>>,
    cx: &gpui::Context<SplatRoot>,
) -> gpui::Div {
    let copied = copied.and_then(kit::Copied::owner);
    let faults = app.recovery.files().flat_map(|file| {
        let reasons = [file.failure(), file.unread.as_deref()];
        reasons
            .into_iter()
            .flatten()
            .map(move |reason| (file, reason))
    });
    let faults = faults.map(|(file, reason)| {
        let (name, key) = match file.drafts.campaign() {
            Some(_) => (app.campaigns.switcher_label(), "campaign"),
            None => ("Settings", "global"),
        };
        let path = file.path.display().to_string();
        let copy = kit::Button::secondary(format!("copy-{key}-draft"), "Copy path")
            .copied(copied == Some(&path))
            .name(format!("Copy {key} draft path"))
            .density(theme::Density::Read)
            .on_click(cx.listener(move |root, _, window, cx| {
                root.copied = Some(kit::Copied::write(path.clone(), path.clone(), window, cx));
                cx.notify();
            }));
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .child(kit::body_text(format!("Drafts for {name}")))
            .child(kit::secondary_text(reason.to_owned()));
        kit::h_flex().gap(theme::S).child(words).child(copy)
    });
    v_flex()
        .min_w_0()
        .gap(theme::S)
        .children(faults)
        .child(kit::secondary_text(app.recovery.advice()))
}

#[derive(PartialEq)]
enum Checkpoint {
    Poll,
    Save,
    Switch,
    Close,
}

impl SplatRoot {
    /// Each act that can change the open campaign asks here first. Splat saves the text that it
    /// writes by itself and copies the open forms to the campaign's draft file. The error says
    /// why the campaign must stay.
    pub(crate) fn leave_campaign(&mut self) -> Result<(), &'static str> {
        self.app.save_texts();
        self.collect_drafts(Checkpoint::Switch);
        self.app.blocked_switch().map_or(Ok(()), Err)?;
        let safe = !self.app.recovery.would_lose_campaign() && self.app.work_is_safe();
        safe.then_some(()).ok_or(crate::unsaved::NOT_COPIED)
    }

    /// `leave_campaign`, for an act that also writes the list of campaigns.
    pub(crate) fn leave_for_list(&mut self) -> Result<(), &'static str> {
        let blocked = self.leave_campaign().err();
        self.app.campaigns.lock(blocked).map_or(Ok(()), Err)
    }

    pub(super) fn poll_drafts(&mut self) {
        let app = &mut self.app;
        self.draft_review.acts.campaign(app.campaigns.active_id());
        let earlier = &mut self.pages.settings.earlier;
        earlier.acts.campaign(app.campaigns.active_id());
        let campaign = app.campaigns.active_campaign();
        let changed = app.recovery.follow(&app.ui_store, campaign.as_ref());
        if changed {
            app.library.release_forms();
            let id = app.campaigns.active_id();
            app.library.acts.campaign(id);
            app.world_page.acts.campaign(id);
            self.pages.world.threads.acts.campaign(id);
            self.pages.world.made.campaign(id);
            app.party.reader.inventory.acts.campaign(id);
            app.processing.acts.campaign(id);
            app.encounters.acts.campaign(id);
            app.encounters.settings_acts().campaign(id);
            app.encounters.open.row_acts.clear();
            if let Some(run) = app.encounters.run_mut() {
                run.added.clear();
            }
            app.tracker_forms.release();
        }
        let library = app.library.loaded.is_some() && !app.library.loading();
        let ready = (library, app.encounters.is_read());
        let loaded = std::mem::replace(&mut app.recovery.ready, ready) != ready;
        let now = frame_clock::now();
        if self.ctx.take(SUBMITTED).is_some() || loaded || changed {
            self.checkpoint();
        } else if now >= self.app.recovery.next {
            self.collect_drafts(Checkpoint::Poll);
        }
        let left = (self.app.recovery.next - now).max(0.);
        self.ctx
            .request_repaint_after(Duration::from_secs_f64(left));
    }

    pub(crate) fn checkpoint(&mut self) {
        self.collect_drafts(Checkpoint::Save);
    }

    pub(crate) fn checkpoint_for_close(&mut self) {
        self.collect_drafts(Checkpoint::Close);
    }

    fn collect_drafts(&mut self, when: Checkpoint) {
        let Self {
            app, pages, ctx, ..
        } = self;
        if matches!(when, Checkpoint::Switch | Checkpoint::Close) {
            pages.canvas.finish_text();
        }
        app.recovery.next = frame_clock::now() + 1.;
        app.collect_drafts(pages, ctx);
        // A switch leaves the campaign's file, or with no campaign the one that has the Library's.
        let left = app.recovery.campaign.is_some();
        for file in app.recovery.files_mut() {
            file.save((when == Checkpoint::Poll).then_some(ctx));
            let leaves = file.drafts.campaign().is_some() == left;
            if when == Checkpoint::Close || when == Checkpoint::Switch && leaves {
                file.confirm_copy();
            }
        }
    }
}
