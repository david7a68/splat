//! Poll only live editors. Close takes the same snapshot immediately. A button or
//! submission key can retire a draft before the next timer tick.
use super::SplatRoot;
use crate::{copy_dialog::CopyDialog, state_context::Slot};
use splat_design::frame_clock;
use std::time::Duration;

pub(super) const SUBMITTED: Slot<()> = Slot::new("checkpoint-after-action");

impl SplatRoot {
    /// Both the rail and Settings can leave this campaign. Open forms which
    /// allow that move must reach the old campaign file before its pages reset.
    pub(crate) fn can_leave_campaign(&mut self) -> bool {
        self.checkpoint();
        !self.app.recovery.would_lose_campaign()
    }

    pub(super) fn poll_drafts(&mut self) {
        let active = self.app.campaigns.active_id();
        let now = frame_clock::now();
        let changed = self
            .app
            .recovery
            .campaign
            .as_ref()
            .and_then(|f| f.drafts.campaign())
            != active;
        self.app.recovery.finish_writes(changed);
        if changed {
            self.app.recovery.switch(&self.app.ui_store, active);
        }
        let ready = (
            self.app.library.loaded() && !self.app.library.loading(),
            self.app.encounters.loaded(),
        );
        let loaded = self.app.recovery.ready != ready;
        self.app.recovery.ready = ready;
        if self.ctx.take(SUBMITTED).is_some() || loaded || changed {
            self.checkpoint();
        } else if now >= self.app.recovery.next {
            self.collect_drafts(true);
        }
        // Another part can take the shared wake early. Re-arm for the original time.
        self.ctx.request_repaint_after(Duration::from_secs_f64(
            (self.app.recovery.next - now).max(0.),
        ));
    }

    pub(super) fn checkpoint(&mut self) {
        self.collect_drafts(false);
    }

    fn collect_drafts(&mut self, background: bool) {
        let Self {
            app, pages, ctx, ..
        } = self;
        app.recovery.next = frame_clock::now() + 1.;
        if let Some(file) = &mut app.recovery.global {
            app.campaigns.recover(&mut file.drafts, &app.dndbeyond);
            app.processing.recover(&mut file.drafts);
        }
        if let Some(file) = app
            .recovery
            .campaign
            .as_mut()
            .or(app.recovery.global.as_mut())
        {
            let drafts = &mut file.drafts;
            app.library.recover(drafts, &app.campaigns);
            CopyDialog::recover(&mut app.copy_dialog, drafts, &app.campaigns, ctx);
            if let Some(active) = app.campaigns.active_campaign()
                && drafts.campaign() == Some(active.id)
            {
                app.sessions.recover(drafts);
                app.timeline.recover(drafts);
                app.world_page
                    .recover(drafts, &active, app.lookup.index().as_deref());
                app.lookup.recover(drafts);
                pages.slash_npcs.recover(drafts);
                app.campaign_content.recover(drafts);
                app.encounters.recover_settings(drafts);
                pages.encounters.recover(&mut app.encounters, drafts);
                if let Some(run) = app.encounters.run_mut() {
                    run.recover(drafts);
                }
                app.party.recover(drafts);
                pages.screen.recover(drafts);
                app.trackers.recover(drafts);
            }
        }
        for file in app
            .recovery
            .global
            .iter_mut()
            .chain(&mut app.recovery.campaign)
        {
            file.save(background.then_some(ctx));
        }
    }
}
