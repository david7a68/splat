//! Local Library edits that do not have a live editor.
use crate::gui::{DiscardedDraft, DraftId, SplatRoot};
use crate::{Splat, library::Library, unsaved::CloseWork};
use splat_content::recovery::key;

impl Splat {
    pub(crate) fn library_draft_rows(&self, failed_only: bool) -> Vec<(String, CloseWork)> {
        let Some(file) = self
            .recovery
            .active_or_global()
            .filter(|file| !failed_only || file.at_risk())
        else {
            return Vec::new();
        };
        let scope = file.drafts.campaign();
        let mut rows = Vec::new();
        for source in Library::waiting_sources(&file.drafts) {
            let label = source.label(&self.campaigns);
            let id = source.key();
            rows.push((
                format!("Review {label}"),
                CloseWork::local("Library", key::LIBRARY_SOURCE, id, move |root| {
                    root.review_library_source(source.clone());
                }),
            ));
        }
        for (source, label) in self.copy_drafts.paused(&self.campaigns) {
            let id = format!("{scope:?}:{}", source.key());
            rows.push((
                label,
                CloseWork::local("Library", key::LIBRARY_COPY, id, move |root| {
                    let app = &mut root.app;
                    if app.copy_dialog.is_none()
                        && app
                            .recovery
                            .active_or_global()
                            .is_some_and(|file| file.drafts.campaign() == scope)
                    {
                        app.copy_dialog =
                            app.copy_drafts.resume(&source, &app.campaigns, &root.ctx);
                    }
                }),
            ));
        }
        rows
    }
}

impl SplatRoot {
    fn review_library_source(&mut self, source: crate::library::WaitingSource) {
        let Some(saved) = self
            .app
            .recovery
            .active_or_global()
            .and_then(|file| source.read(&file.drafts))
        else {
            return;
        };
        let available = source.registered(&self.app.campaigns);
        let reason = if available {
            "Finish the open edit to resume this draft."
        } else {
            "Register the original package in Library to resume this draft."
        };
        self.review_draft(
            DraftId::Library(source.key()),
            source.label(&self.app.campaigns),
            reason.into(),
            saved.words().to_owned(),
            move |root| {
                if source.registered(&root.app.campaigns) != available
                    || !source.discard(
                        &mut root.app.recovery.active_or_global_mut()?.drafts,
                        &saved,
                    )
                {
                    return None;
                }
                let waiting = source.clone();
                let saved = saved.clone();
                Some(DiscardedDraft::new(
                    move |app, _| {
                        app.recovery
                            .active_or_global()
                            .is_some_and(|file| waiting.vacant(&file.drafts, &app.library))
                    },
                    move |app, _| {
                        let file = app.recovery.active_or_global_mut();
                        file.map(|file| file.drafts.restore_source(&saved))
                            .is_some()
                    },
                ))
            },
        );
    }
}
