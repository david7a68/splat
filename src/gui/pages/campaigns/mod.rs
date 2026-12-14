//! The Campaign page's tabs (state: `src/campaigns.rs`, `src/campaign_content.rs`,
//! `src/campaign_content/`). The shell draws the page's header and tabs (`SplatRoot::campaign_page`).
mod link;
mod packages;
mod run_settings;
#[cfg(test)]
mod tests;

use crate::gui::theme::{FORM_WIDTH, L, READER_MEASURE, S, SCROLL_BAR_WIDTH, XXL};
use crate::gui::{SplatRoot, kit};
use gpui::{AnyElement, Context, Div, ParentElement, Pixels, Styled, Window};

/// Leave a gap between the page's scroll bar and the forms or list beside it.
fn content_width(page: Pixels) -> Pixels {
    page - SCROLL_BAR_WIDTH - S
}

/// Keep the two groups in reading and Tab order, including beside an open side panel.
/// Each needs room for its help before they share a line. Return the width for a shared save row.
fn form_groups(page: Pixels, first: Div, second: Div) -> (Div, Pixels) {
    let room = content_width(page);
    if room >= READER_MEASURE * 2.0 + XXL {
        let width = room.min(FORM_WIDTH * 2.0 + XXL);
        let groups = kit::flex_row()
            .w(width)
            .items_start()
            .gap(XXL)
            .children([first, second].map(|group| group.flex_1().min_w_0()));
        (groups, width)
    } else {
        let width = room.min(FORM_WIDTH);
        (
            kit::v_flex().w(width).gap(L).child(first).child(second),
            width,
        )
    }
}

/// This area's GPUI-only state, kept in `root.pages.campaigns`.
#[derive(Default)]
pub struct State {
    pub(crate) focus_session_folder: bool,
    /// Link and folder's `Technical details` is open.
    pub(crate) details_open: bool,
    /// Packages' issue list as the DM left it, one setting for each value of flag presence
    /// (`[without flags, with flags]`). A list not yet toggled starts open with flags, else closed;
    /// a change of count keeps the setting.
    pub(crate) issues_open: [Option<bool>; 2],
    /// First row of a long review. Each group fits the available height.
    pub(crate) review_start: usize,
    pub(crate) focus_repair: Option<String>,
    pub(crate) repair_editors: std::collections::HashMap<(uuid::Uuid, String), kit::EditorHandle>,
    /// The repairs whose editor is open, by their files.
    pub(crate) repairs_open: std::collections::BTreeSet<String>,
    /// Packages' needed list: its scroll and its active row. A new search clears the row.
    pub(crate) needed: crate::gui::kit::KeyList,
    /// Packages' column of packages (and `Needed by your entries`): its keys (`kit::Keys`).
    pub(crate) packages: crate::gui::kit::KeyList,
    /// A package's entries: their keys, and their index by the list they were made for.
    pub(crate) entries: crate::gui::kit::KeyList,
    pub(crate) entries_index: crate::gui::kit::KeptIndex,
}

/// Ctrl+S on the Campaign page (`pages::save_key`): the shown tab's save, exactly when its button
/// can (`Save selections`, `Save run settings`, `Save session folder`, `Save run folder`).
pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    match root.app.campaign_tab() {
        crate::CampaignTab::Packages => {
            if let Some(active) = root.app.campaigns.active_campaign() {
                packages::save_key(root, &active);
            }
        }
        crate::CampaignTab::RunSettings => {
            let Some(active) = root.app.campaigns.active_campaign() else {
                return;
            };
            if root
                .app
                .encounters
                .run_row(&active)
                .is_some_and(|row| row.state.can_save())
            {
                root.app.encounters.save_run_settings(&active);
            }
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

/// Campaign → Packages.
pub(crate) fn render_packages(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    packages::render(root, window, cx)
}

/// Campaign → Rules and runs (`Encounters::run_settings`).
pub(crate) fn render_run_settings(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    run_settings::render(root, window, cx)
}

/// Campaign → Link and folder.
pub(crate) fn render_link(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    link::render(root, window, cx)
}
