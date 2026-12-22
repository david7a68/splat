//! When the window writes local drafts: once a second, after a submit, and before it leaves.
use super::{SplatRoot, kit, theme};
use crate::state_context::Slot;
use gpui::{InteractiveElement, ParentElement, Styled, div};
use kit::WithTooltip;
use splat_design::frame_clock;
use std::time::Duration;

pub(super) const SUBMITTED: Slot<()> = Slot::new("checkpoint-after-action");

/// Each draft file that failed, its path and what the DM can do.
pub(super) fn fault_details(
    app: &crate::Splat,
    copied: Option<&kit::Copied<String>>,
    cx: &gpui::Context<SplatRoot>,
) -> gpui::Div {
    let copied = copied.and_then(kit::Copied::owner);
    let faults = app.recovery.faults().map(|fault| {
        let (name, key) = match fault.campaign {
            true => (app.campaigns.switcher_label(), "campaign"),
            false if app.recovery.campaign.is_some() => ("Settings", "global"),
            false => ("Settings and the Library", "global"),
        };
        let does = if fault.writing { "save" } else { "read" };
        let path = fault.path.display().to_string();
        let reason = format!("{path} · {}", fault.reason);
        let line = kit::text::path_line(theme::Type::Small, theme::colors().muted, path.clone())
            .id(format!("draft-path-{key}"))
            .with_tooltip(reason.clone());
        let copy = kit::Button::secondary(format!("copy-{key}-draft"), "Copy path")
            .copied(copied == Some(&path))
            .name(format!("Copy {key} draft path"))
            .hint(reason)
            .density(theme::Density::Read)
            .on_click(cx.listener(move |root, _, window, cx| {
                let copied = kit::Copied::write(path.clone(), path.clone(), window, cx);
                root.copied_draft = Some(copied);
                cx.notify();
            }));
        let line = div().flex_1().min_w_0().child(line);
        kit::v_flex()
            .min_w_0()
            .child(kit::body_text(format!(
                "Splat cannot {does} drafts for {name}."
            )))
            .child(kit::h_flex().gap(theme::S).child(line).child(copy))
    });
    kit::v_flex()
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
    /// Save the open forms to the campaign's draft file. False when that copy is not safe.
    pub(crate) fn can_leave_campaign(&mut self) -> bool {
        self.collect_drafts(Checkpoint::Switch);
        !self.app.recovery.would_lose_campaign()
    }

    pub(super) fn poll_drafts(&mut self) {
        let app = &mut self.app;
        let campaign = app.campaigns.active_campaign();
        let changed = app.recovery.follow(&app.ui_store, campaign.as_ref());
        if changed {
            app.library.release_forms();
        }
        let ready = (
            app.library.loaded() && !app.library.loading(),
            app.encounters.loaded(),
        );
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
        app.recovery.next = frame_clock::now() + 1.;
        app.collect_drafts(pages, ctx);
        for file in app.recovery.files_mut() {
            file.save((when == Checkpoint::Poll).then_some(ctx));
            let campaign = file.drafts.campaign().is_some();
            if when == Checkpoint::Close || when == Checkpoint::Switch && campaign {
                file.confirm_copy();
            }
        }
        let failed = app.recovery.files().any(crate::recovery::File::at_risk);
        app.recovery.at_risk = match failed {
            true => app.local_drafts(pages, true),
            false => Vec::new(),
        };
    }
}
