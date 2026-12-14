use super::*;
use crate::CombatFolder;
/// A settings form, the one registration of its draft (`docs/design-system.md`, How settings
/// apply). Its save row (`kit::SaveRow`, built only for a form here), the rail's draft status,
/// the close guard, the close prompt's line and its Keep editing all read this one list, so a
/// form cannot be in one of them and missing from another, and each goes back to its own tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsForm {
    /// Campaign → Packages: the package selections, with Reload from disk.
    Packages,
    /// Campaign → Rules and runs.
    RunSettings,
    /// Campaign → Link and folder: the Session folder.
    SessionFolder,
    /// Campaign → Link and folder: one destination for combat files.
    CombatFolder(CombatFolder),
    /// The campaign details form (name and folder), on Settings → Account and Link and folder.
    CampaignDetails,
    /// Settings → Recording and processing.
    Recording,
}

impl SettingsForm {
    pub(crate) const ALL: [Self; 8] = [
        Self::Packages,
        Self::RunSettings,
        Self::SessionFolder,
        Self::CombatFolder(CombatFolder::Runs),
        Self::CombatFolder(CombatFolder::Encounters),
        Self::CombatFolder(CombatFolder::Groups),
        Self::CampaignDetails,
        Self::Recording,
    ];

    /// The ids of its save row's controls: `{id}-save`, `{id}-discard`, `{id}-cancel`.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Packages => "content",
            Self::RunSettings => "run-settings",
            Self::SessionFolder => "session-folder",
            Self::CombatFolder(CombatFolder::Runs) => "run-folder",
            Self::CombatFolder(CombatFolder::Encounters) => "encounter-folder",
            Self::CombatFolder(CombatFolder::Groups) => "group-folder",
            Self::CampaignDetails => "campaign-details",
            Self::Recording => "recording-settings",
        }
    }

    /// The rail's words while it holds a draft.
    pub(crate) fn draft_word(self) -> &'static str {
        match self {
            Self::Packages => CAMPAIGN_DRAFT,
            Self::RunSettings => encounters::RUN_SETTINGS_DRAFT,
            Self::SessionFolder => "Session folder draft",
            Self::CombatFolder(CombatFolder::Runs) => "Run folder draft",
            Self::CombatFolder(CombatFolder::Encounters) => "Encounter folder draft",
            Self::CombatFolder(CombatFolder::Groups) => "Group folder draft",
            Self::CampaignDetails => "Campaign details draft",
            Self::Recording => "Recording settings draft",
        }
    }

    /// The page and tab that hold it.
    pub(crate) fn place(self) -> PageTab {
        match self {
            Self::Packages => PageTab::Campaign(CampaignTab::Packages),
            Self::RunSettings => PageTab::Campaign(CampaignTab::RunSettings),
            Self::SessionFolder | Self::CombatFolder(_) => PageTab::Campaign(CampaignTab::Link),
            Self::CampaignDetails => PageTab::Settings(SettingsTab::Account),
            Self::Recording => PageTab::Settings(SettingsTab::Recording),
        }
    }

    /// The form holds changes that are not saved.
    pub(crate) fn unsaved(self, app: &Splat) -> bool {
        match self {
            Self::Packages => app.campaign_content.selections_changed(),
            Self::RunSettings => app.encounters.settings_unsaved(),
            Self::SessionFolder => app.sessions.folder_unsaved(),
            Self::CombatFolder(kind) => app.encounters.folder_unsaved(kind),
            Self::CampaignDetails => {
                app.campaigns.editing().is_some() && !app.campaigns.form_unchanged()
            }
            Self::Recording => app.processing.settings_unsaved(),
        }
    }

    /// The close prompt's line for its draft; `campaign` is the open campaign's name.
    pub(super) fn close_line(self, campaign: &str) -> String {
        match self {
            Self::Packages => format!("Package selections for {campaign} have unsaved changes."),
            Self::RunSettings => format!("Run settings for {campaign} have unsaved changes."),
            Self::SessionFolder => {
                format!("The session folder for {campaign} has unsaved changes.")
            }
            Self::CombatFolder(kind) => format!(
                "The {} for {campaign} has unsaved changes.",
                kind.label().to_lowercase()
            ),
            Self::CampaignDetails => "Campaign details have unsaved changes.".to_owned(),
            Self::Recording => "Recording and processing settings have unsaved changes.".to_owned(),
        }
    }
}
