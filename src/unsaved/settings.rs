use super::{CloseWork, key};
use crate::{CampaignTab, CombatFolder, PageTab, SettingsTab, Splat};

/// A form in Settings or Campaign that its own Save writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsForm {
    Packages,
    RunSettings,
    SessionFolder,
    CombatFolder(CombatFolder),
    CampaignDetails,
    Recording,
}

struct Facts {
    /// The ids of its save row's controls: `{id}-save`, `{id}-discard`, `{id}-cancel`.
    id: &'static str,
    draft_word: &'static str,
    tab: PageTab,
    draft: Option<&'static str>,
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

    fn facts(self) -> Facts {
        use PageTab::{Campaign, Settings};
        let facts = |id, draft_word, tab, draft| Facts {
            id,
            draft_word,
            tab,
            draft,
        };
        let folder = |id, word| facts(id, word, Campaign(CampaignTab::Link), None);
        match self {
            Self::Packages => facts(
                "content",
                "Package selections draft",
                Campaign(CampaignTab::Packages),
                Some(key::PACKAGE_CHOICES),
            ),
            Self::RunSettings => facts(
                "run-settings",
                crate::encounters::RUN_SETTINGS_DRAFT,
                Campaign(CampaignTab::RunSettings),
                Some(key::RUN_SETTINGS),
            ),
            Self::SessionFolder => folder("session-folder", "Session folder draft"),
            Self::CombatFolder(CombatFolder::Runs) => folder("run-folder", "Run folder draft"),
            Self::CombatFolder(CombatFolder::Encounters) => {
                folder("encounter-folder", "Encounter folder draft")
            }
            Self::CombatFolder(CombatFolder::Groups) => {
                folder("group-folder", "Group folder draft")
            }
            Self::CampaignDetails => facts(
                "campaign-details",
                "Campaign details draft",
                Settings(SettingsTab::Account),
                None,
            ),
            Self::Recording => facts(
                "recording-settings",
                "Recording settings draft",
                Settings(SettingsTab::Recording),
                Some(key::RECORDING),
            ),
        }
    }

    pub(crate) fn id(self) -> &'static str {
        self.facts().id
    }

    pub(crate) fn draft_word(self) -> &'static str {
        self.facts().draft_word
    }

    /// The form that the local draft `key` holds.
    pub(crate) fn for_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|form| form.facts().draft == Some(key))
    }

    pub(super) fn work(self) -> CloseWork {
        let Facts { tab, draft, .. } = self.facts();
        CloseWork::new(tab.page().name(), draft, move |root| {
            let app = &mut root.app;
            app.open_tab(tab);
            if self == Self::Recording && app.processing.key_close_warning().is_some() {
                app.processing.clear_focus();
                root.pages.settings.recording.resume_key();
            }
        })
    }

    pub(crate) fn unsaved(self, app: &Splat) -> bool {
        match self {
            Self::Packages => app.campaign_content.selections_changed(),
            Self::RunSettings => app.encounters.settings_unsaved(),
            Self::SessionFolder => app.sessions.folder_unsaved(),
            Self::CombatFolder(kind) => app.encounters.folder_unsaved(kind),
            Self::CampaignDetails => app.campaigns.details_pending(),
            Self::Recording => app.processing.settings_unsaved(),
        }
    }

    pub(super) fn close_line(self, app: &Splat) -> Option<String> {
        let what = match self {
            Self::Packages => "Package selections",
            Self::RunSettings => "Run settings",
            Self::Recording if app.processing.settings_draft() => {
                return Some("Recording and processing settings have unsaved changes.".to_owned());
            }
            _ => return None,
        };
        let campaign = app.campaigns.active_campaign();
        let name = campaign.map_or_else(|| "this campaign".to_owned(), |campaign| campaign.name);
        self.unsaved(app)
            .then(|| format!("{what} for {name} have unsaved changes."))
    }
}
