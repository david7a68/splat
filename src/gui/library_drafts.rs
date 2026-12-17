//! Local Library edits that do not have a live editor.
use crate::gui::{DiscardedDraft, SplatRoot};
use crate::{Splat, library::Library, recovery::File, unsaved::CloseWork};
use splat_content::recovery::key;

impl Splat {
    fn library_file(&self) -> Option<&File> {
        self.recovery
            .campaign
            .as_ref()
            .or(self.recovery.global.as_ref())
    }

    fn library_file_mut(&mut self) -> Option<&mut File> {
        self.recovery
            .campaign
            .as_mut()
            .or(self.recovery.global.as_mut())
    }

    pub(crate) fn library_draft_rows(&self, failed_only: bool) -> Vec<(String, CloseWork)> {
        let Some(file) = self.library_file() else {
            return Vec::new();
        };
        if failed_only && (file.failure().is_none() || !file.drafts.changed()) {
            return Vec::new();
        }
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
                            .library_file()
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
            .library_file()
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
            source.key(),
            source.label(&self.app.campaigns),
            reason.into(),
            saved.words().to_owned(),
            move |root| {
                if source.registered(&root.app.campaigns) != available
                    || !source.discard(&mut root.app.library_file_mut()?.drafts, &saved)
                {
                    return None;
                }
                let waiting = source.clone();
                let saved = saved.clone();
                let live = move |root: &SplatRoot| {
                    root.app
                        .library_file()
                        .is_some_and(|file| waiting.vacant(&file.drafts, &root.app.library))
                };
                Some(DiscardedDraft::new(live.clone(), move |root| {
                    live(root)
                        && root
                            .app
                            .library_file_mut()
                            .is_some_and(|file| file.drafts.restore_source(&saved))
                }))
            },
        );
    }
}
