mod link;
mod packages;
mod run_settings;
#[cfg(test)]
mod tests;
use super::settings::campaign_list;
use crate::gui::SplatRoot;
use crate::sessions::page::FolderAct;
use crate::{CampaignTab, SettingsForm};
pub(crate) use link::render as render_link;
pub(crate) use packages::{State, add_package, render as render_packages};
pub(crate) use run_settings::render as render_run_settings;

pub(crate) fn save_key(root: &mut SplatRoot) {
    let form = match root.app.campaign_tab() {
        CampaignTab::Packages => return packages::save_key(root),
        CampaignTab::RunSettings => Some(SettingsForm::RunSettings),
        CampaignTab::Link => campaign_list::campaign_save(root),
    };
    let Some(active) = root.app.campaigns.active_campaign() else {
        return;
    };
    match form {
        Some(SettingsForm::RunSettings) => root.app.encounters.save_run_settings(&active),
        Some(SettingsForm::CampaignDetails) => campaign_list::commit(root),
        Some(SettingsForm::CombatFolder(kind)) => {
            let encounters = &mut root.app.encounters;
            let save = encounters.folder_save(kind, &active);
            if save.is_some_and(|save| save.can_save()) {
                encounters.save_folder(kind, &active);
            }
        }
        Some(SettingsForm::SessionFolder) => {
            let lock = root.app.blocked_campaign_edit();
            let crate::Splat {
                sessions, timeline, ..
            } = &mut root.app;
            if sessions.folder_save(timeline, lock).can_save() {
                sessions.folder_act(timeline, FolderAct::Save);
            }
        }
        _ => {}
    }
}
