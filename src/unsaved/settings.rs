use super::*;
use crate::CombatFolder;

// Declare the save rows in display order. A folder has one row per destination.
macro_rules! forms {
    ($($before:ident => $first:ident,)* ; $folder:ident($kind:ident) => $owner:ident; $($after:ident => $last:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum SettingsForm { $($before,)* $folder($kind), $($after,)* }

        impl SettingsForm {
            pub(super) fn all() -> impl Iterator<Item = Self> {
                [$(Self::$before,)*].into_iter()
                    .chain($kind::ALL.map(Self::$folder))
                    .chain([$(Self::$after,)*])
            }

            #[deny(clippy::wildcard_enum_match_arm)]
            pub(super) fn editor(self) -> Editor {
                match self {
                    $(Self::$before => Editor::$first,)*
                    Self::$folder(_) => Editor::$owner,
                    $(Self::$after => Editor::$last,)*
                }
            }
        }
    };
}

forms! {
    Packages => Packages,
    RunSettings => RunSettings,
    SessionFolder => Sessions,
    ; CombatFolder(CombatFolder) => RunSettings;
    CampaignDetails => Campaigns,
    Recording => Recording,
}

#[deny(clippy::wildcard_enum_match_arm)]
impl SettingsForm {
    pub(crate) fn for_key(key: &str) -> Option<Self> {
        Self::all().find(|form| super::close::matches_key(form.key(), key))
    }
    pub(super) fn destination(self, protection: Protection) -> CloseWork {
        let tab = self.place();
        CloseWork::new(tab.page().name(), protection, move |root| {
            let app = &mut root.app;
            app.open_tab(tab);
            if self == Self::Recording && app.processing.key_close_warning().is_some() {
                app.processing.clear_focus();
                root.pages.settings.recording.resume_key();
            }
        })
        .link(Link::Settings(self))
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
    pub(super) fn close_line(self, app: &Splat, campaign: &str) -> Option<String> {
        Some(match self {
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
            Self::Recording if !app.processing.settings_draft() => return None,
            Self::Recording => "Recording and processing settings have unsaved changes.".to_owned(),
        })
    }
}
