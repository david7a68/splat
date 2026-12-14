//! Poll only live editors. Close takes the same snapshot immediately. A button or
//! submission key can retire a draft before the next timer tick.
use super::SplatRoot;
use crate::{copy_dialog::CopyDialog, state_context::Slot};
use splat_design::frame_clock;
use std::time::Duration;

pub(super) const SUBMITTED: Slot<()> = Slot::new("checkpoint-after-action");

/// The rail and close prompt identify each local file and give the same remedy.
pub(super) fn fault_details(
    app: &crate::Splat,
    copied: Option<&super::kit::Copied<String>>,
    cx: &gpui::Context<SplatRoot>,
) -> gpui::Div {
    use super::{kit, theme};
    use gpui::{InteractiveElement, ParentElement, Styled, div};
    use kit::WithTooltip;
    let mut details = kit::v_flex().min_w_0().gap(theme::S);
    for fault in app.recovery.faults() {
        let (name, key) = if fault.campaign {
            (app.campaigns.switcher_label(), "campaign")
        } else if app.recovery.campaign.is_some() {
            ("Settings", "global")
        } else {
            ("Settings and the Library", "global")
        };
        let words = if fault.writing { "save" } else { "read" };
        let path = fault.path.display().to_string();
        let reason = format!("{path} · {}", fault.reason);
        let line = kit::text::path_line(theme::Type::Small, theme::colors().muted, path.clone())
            .id(format!("draft-path-{key}"))
            .with_tooltip(reason.clone());
        let label = if copied.and_then(kit::Copied::owner) == Some(&path) {
            "Copied"
        } else {
            "Copy path"
        };
        details = details.child(
            kit::v_flex()
                .min_w_0()
                .child(kit::body_text(format!(
                    "Splat cannot {words} drafts for {name}."
                )))
                .child(
                    kit::h_flex()
                        .gap(theme::S)
                        .child(div().flex_1().min_w_0().child(line))
                        .child(
                            kit::Button::secondary(format!("copy-{key}-draft"), label)
                                .reserve_label("Copy path")
                                .name(format!("Copy {key} draft path"))
                                .hint(reason)
                                .density(theme::Density::Read)
                                .on_click(cx.listener(move |root, _, window, cx| {
                                    root.copied_draft = Some(kit::Copied::write(
                                        path.clone(),
                                        path.clone(),
                                        window,
                                        cx,
                                    ));
                                    cx.notify();
                                })),
                        ),
                ),
        );
    }
    details.child(kit::secondary_text(app.recovery.advice()))
}

impl SplatRoot {
    /// Both the rail and Settings can leave this campaign. Open forms which
    /// allow that move must reach the old campaign file before its pages reset.
    pub(crate) fn can_leave_campaign(&mut self) -> bool {
        self.checkpoint();
        !self.app.recovery.would_lose_campaign()
    }

    pub(super) fn poll_drafts(&mut self) {
        let now = frame_clock::now();
        let changed = self.app.recovery.follow(
            &self.app.ui_store,
            self.app.campaigns.active_campaign().as_ref(),
        );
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
                pages.world.recover_threads(drafts, active.id);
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
