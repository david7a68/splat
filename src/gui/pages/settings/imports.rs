//! A remote import belongs to this computer and the remote ID, even while offline.
use crate::{
    Page, SettingsTab, Splat,
    gui::{DiscardedDraft, SplatRoot},
    unsaved::CloseWork,
};

impl Splat {
    fn import_target(&self, id: &str) -> Option<&str> {
        self.dndbeyond
            .remotes()
            .find(|row| row.id == id && self.campaigns.linked_campaign(id).is_none())
            .map(|row| row.name)
    }

    pub(crate) fn import_draft_rows(&self, failed_only: bool) -> Vec<(String, CloseWork)> {
        if failed_only
            && !self
                .recovery
                .global
                .as_ref()
                .is_some_and(|file| file.failure().is_some() && file.drafts.changed())
        {
            return Vec::new();
        }
        self.campaigns
            .import_drafts()
            .map(|(id, remote)| {
                let target = self.import_target(id);
                let name = target.unwrap_or(remote);
                let label = if name.trim().is_empty() {
                    format!("Import #{id}")
                } else {
                    format!("Import {name} · #{id}")
                };
                let id = id.to_owned();
                let live = target.is_some();
                let title = if live {
                    label.clone()
                } else {
                    format!("Review {label}")
                };
                let work = CloseWork::local(
                    "Import in Settings",
                    "campaign-import",
                    format!("global-{id}-{live}"),
                    move |root| {
                        let app = &mut root.app;
                        if let Some(name) =
                            app.import_target(&id).filter(|_| live).map(str::to_owned)
                        {
                            if app.campaigns.importing(&id)
                                || app.campaigns.parked_import(&id).is_some()
                            {
                                app.campaigns.begin_import(&id, &name);
                                app.settings_tab = SettingsTab::Account;
                                app.page = Page::Settings;
                                root.pages.settings.import_open = Some(true);
                                root.pages.settings.reveal = Some(super::Reveal::Import);
                            }
                        } else if !live && app.import_target(&id).is_none() {
                            review(root, id.clone(), label.clone());
                        }
                    },
                );
                (title, work)
            })
            .collect()
    }
}

fn review(root: &mut SplatRoot, id: String, label: String) {
    let Some(fields) = root.app.campaigns.parked_import(&id) else {
        return;
    };
    let seen = fields.revision();
    let words = format!("{}\n{}", fields.0, fields.1);
    let reason = if root.app.campaigns.linked_campaign(&id).is_some() {
        "This campaign is already linked. Unlink it to resume this import."
    } else {
        "This campaign is missing from the list. Connect and refresh D&D Beyond to resume the import."
    };
    root.review_draft(
        format!("global:campaign-import:{id}"),
        label,
        reason.into(),
        words,
        move |root| {
            if root.app.import_target(&id).is_some() {
                return None;
            }
            let draft = root.app.campaigns.discard_import(&id, seen)?;
            let (live, restore) = (id.clone(), id.clone());
            Some(DiscardedDraft::new(
                move |root| root.app.campaigns.import_discarded(&live, seen),
                move |root| root.app.campaigns.undo_import_discard(&restore, &draft),
            ))
        },
    );
}
