mod link;
mod packages;
mod run_settings;
#[cfg(test)]
mod tests;
use super::settings::campaign_list;
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Button, Message, Tone};
use crate::sessions::page::FolderAct;
use crate::{CampaignTab, SettingsForm};
use gpui::{AnyElement, Context, IntoElement};
pub(crate) use link::render as render_link;
pub(crate) use packages::{State, add_package, render as render_packages};
pub(crate) use run_settings::render as render_run_settings;

/// Both tabs read the same settings. Packages owns the campaign repair and retry actions.
pub(super) fn settings_problem(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let encounters = &root.app.encounters;
    let error = encounters.settings_read_error()?;
    // Settings names the campaign folder before the same diagnostic. Keep that
    // fuller message only when the two independent reads report the same fault.
    let campaigns = &root.app.campaigns;
    let words = campaigns
        .active_id()
        .and_then(|id| campaigns.manifest_error(id))
        .filter(|fault| fault.ends_with(error))
        .unwrap_or(error);
    let words = match campaigns.active_id() {
        Some(id) => campaign_list::file_error(campaigns, id, words),
        None => words.to_owned(),
    };
    let mut message = Message::new(Tone::Error, words);
    if encounters.is_read() {
        message = message.detail(kit::secondary_text(
            "Splat still shows the last settings it could read.",
        ));
    }
    let open = Button::secondary("settings-packages", "Check Packages").on_click(kit::clicked(
        cx,
        |root| {
            root.app.campaign_content.refresh_destination();
            root.app.set_campaign_tab(CampaignTab::Packages);
        },
    ));
    Some(message.action(open).into_any_element())
}

pub(crate) fn save_key(root: &mut SplatRoot) {
    let form = match root.app.campaign_tab() {
        CampaignTab::Packages => return,
        CampaignTab::RunSettings => Some(SettingsForm::RunSettings),
        CampaignTab::Link => campaign_list::campaign_save(root),
    };
    let Some(active) = root.app.campaigns.active_campaign() else {
        return;
    };
    match form {
        Some(SettingsForm::RunSettings) => root.app.encounters.save_run_settings(&active),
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
