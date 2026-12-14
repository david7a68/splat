use super::*;
use crate::CombatFolder;

/// The same form identifies its save row, rail link, close row and destination.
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
    pub(crate) fn for_key(key: &str) -> Option<Self> {
        registrations()
            .flat_map(|editor| editor.settings)
            .find_map(|&(_, form)| super::close::matches_key(form.key(), key).then_some(form))
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::CampaignDetails => key::CAMPAIGN_DETAILS,
            Self::Recording => key::RECORDING,
            Self::Packages => key::PACKAGE_CHOICES,
            Self::RunSettings | Self::CombatFolder(_) => key::RUN_SETTINGS,
            Self::SessionFolder => key::SESSION_FOLDER,
        }
    }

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
