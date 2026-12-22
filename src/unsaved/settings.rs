use super::{Lock, Work, key};
use crate::{CampaignTab, CombatFolder, PageTab, SettingsTab, Splat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsForm {
    Packages,
    RunSettings,
    SessionFolder,
    CombatFolder(CombatFolder),
    CampaignDetails,
    Recording,
}

impl SettingsForm {
    const ALL: [Self; 8] = [
        Self::Packages,
        Self::RunSettings,
        Self::SessionFolder,
        Self::CombatFolder(CombatFolder::Runs),
        Self::CombatFolder(CombatFolder::Encounters),
        Self::CombatFolder(CombatFolder::Groups),
        Self::CampaignDetails,
        Self::Recording,
    ];

    /// The id starts the ids of its save row's controls: `{id}-save`, `{id}-discard`,
    /// `{id}-cancel`. A folder and the details keep no local draft: they are short.
    fn facts(self) -> (&'static str, &'static str, PageTab, &'static str, Lock) {
        let link = PageTab::Campaign(CampaignTab::Link);
        match self {
            Self::Packages => {
                let tab = PageTab::Campaign(CampaignTab::Packages);
                (
                    "content",
                    "Package selections",
                    tab,
                    key::PACKAGE_CHOICES,
                    Lock::Always,
                )
            }
            Self::RunSettings => {
                let tab = PageTab::Campaign(CampaignTab::RunSettings);
                (
                    "run-settings",
                    "Run settings",
                    tab,
                    key::RUN_SETTINGS,
                    Lock::Switch,
                )
            }
            Self::SessionFolder => ("session-folder", "Session folder", link, "", Lock::Switch),
            Self::CombatFolder(CombatFolder::Runs) => {
                ("run-folder", "Run folder", link, "", Lock::Switch)
            }
            Self::CombatFolder(CombatFolder::Encounters) => (
                "encounter-folder",
                "Encounter folder",
                link,
                "",
                Lock::Switch,
            ),
            Self::CombatFolder(CombatFolder::Groups) => {
                ("group-folder", "Group folder", link, "", Lock::Switch)
            }
            Self::CampaignDetails => {
                let tab = PageTab::Settings(SettingsTab::Account);
                ("campaign-details", "Campaign details", tab, "", Lock::Never)
            }
            Self::Recording => {
                let tab = PageTab::Settings(SettingsTab::Recording);
                (
                    "recording-settings",
                    "Recording settings",
                    tab,
                    key::RECORDING,
                    Lock::Never,
                )
            }
        }
    }

    pub(crate) fn id(self) -> &'static str {
        self.facts().0
    }

    pub(crate) fn unsaved(self, app: &Splat) -> bool {
        match self {
            Self::Packages => app.campaign_content.dirty(),
            Self::RunSettings => app.encounters.settings_unsaved(),
            Self::SessionFolder => app.sessions.folder_unsaved(),
            Self::CombatFolder(kind) => app.encounters.folder_unsaved(kind),
            Self::CampaignDetails => app.campaigns.details_pending(),
            Self::Recording => app.processing.settings_draft(),
        }
    }
}

pub(super) fn work(app: &Splat, rows: &mut Vec<Work>) {
    let campaign = app.campaigns.active_campaign();
    let campaign = campaign.map_or_else(|| "this campaign".to_owned(), |campaign| campaign.name);
    if let Some(line) = app.processing.key_close_warning() {
        let open = |root: &mut crate::gui::SplatRoot| {
            root.app.open_tab(PageTab::Settings(SettingsTab::Recording));
            root.app.processing.clear_focus();
            root.pages.settings.recording.resume_key();
        };
        // No local draft holds a credential.
        rows.push(Work {
            line,
            ..Work::new("api-key", "API key", "Settings", open)
        });
    }
    let forms = SettingsForm::ALL
        .into_iter()
        .filter(|form| form.unsaved(app));
    rows.extend(forms.map(|form| {
        let (id, name, tab, draft, lock) = form.facts();
        let line = match form {
            SettingsForm::Packages | SettingsForm::RunSettings => {
                format!("{name} for {campaign} have unsaved changes.")
            }
            SettingsForm::Recording => {
                "Recording and processing settings have unsaved changes.".to_owned()
            }
            _ => String::new(),
        };
        let open = move |root: &mut crate::gui::SplatRoot| {
            root.app.open_tab(tab);
        };
        let work = Work::new(id, format!("{name} draft"), tab.page().name(), open);
        Work {
            line,
            draft,
            lock,
            ..work
        }
    }));
}
