mod link;
mod packages;
mod run_settings;
#[cfg(test)]
mod tests;
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, Window};
#[derive(Default)]
pub struct State {
    pub(crate) focus_session_folder: bool,
    pub(crate) details_open: bool,
    pub(crate) issues_open: [Option<bool>; 2],
    pub(crate) review_start: usize,
    pub(crate) focus_repair: Option<String>,
    pub(crate) repair_editors: std::collections::HashMap<(uuid::Uuid, String), kit::EditorHandle>,
    pub(crate) repairs_open: std::collections::BTreeSet<String>,
    pub(crate) packages: crate::gui::kit::KeyList,
    pub(crate) entries: crate::gui::kit::KeyList,
    pub(crate) entries_index: crate::gui::kit::KeptIndex,
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    match root.app.campaign_tab() {
        crate::CampaignTab::Packages => {
            if root.app.campaigns.active_campaign().is_some() {
                packages::save_key(root);
            }
        }
        crate::CampaignTab::RunSettings => {
            let Some(active) = root.app.campaigns.active_campaign() else {
                return;
            };
            root.app.encounters.save_run_settings(&active);
        }
        crate::CampaignTab::Link => {
            use super::settings::campaign_list;
            match campaign_list::campaign_save(root) {
                Some(crate::SettingsForm::CampaignDetails) => campaign_list::save_details_key(root),
                Some(crate::SettingsForm::CombatFolder(kind)) => {
                    if let Some(active) = root.app.campaigns.active_campaign()
                        && root
                            .app
                            .encounters
                            .folder_row(kind, &active)
                            .is_some_and(|row| row.state.can_save())
                    {
                        root.app.encounters.save_folder(kind, &active);
                    }
                }
                Some(crate::SettingsForm::SessionFolder) => {
                    let lock =
                        crate::campaigns::Campaigns::link_lock(root.app.blocked_campaign_edit());
                    let crate::Splat {
                        sessions, timeline, ..
                    } = &mut root.app;
                    if sessions
                        .folder_row(timeline, lock)
                        .is_some_and(|(state, _)| state.can_save())
                    {
                        sessions.folder_act(timeline, crate::sessions::page::FolderAct::Save);
                    }
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn render_packages(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, Option<kit::title::Reload>) {
    packages::render(root, window, cx)
}

pub(crate) fn render_run_settings(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    run_settings::render(root, window, cx)
}

pub(crate) fn render_link(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    link::render(root, window, cx)
}
