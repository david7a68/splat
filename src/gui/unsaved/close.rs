use super::*;
use crate::sessions::page::CloseWork as Session;

impl CloseWork {
    pub(crate) fn loses_on_close(self, saved_party: bool) -> bool {
        match self {
            Self::Background | Self::PartyInventory | Self::PartyAction => false,
            Self::PartySync => !saved_party,
            Self::Sync { loses } => loses,
            _ => true,
        }
    }

    pub(crate) fn fallback(self) -> Option<&'static str> {
        match self {
            Self::Session(Session::Note) => Some(key::SESSION_NOTE),
            Self::Session(Session::Template) => Some(key::TEMPLATE_BODY),
            Self::Timeline => Some(key::TIMELINE_FAILED),
            Self::World(_) | Self::Lookup(_) => Some(key::WORLD_TEXT),
            _ => None,
        }
    }

    /// A failed direct write, a running operation or unconfirmed sync still needs a decision.
    pub(crate) fn owns(self, key: &str) -> bool {
        match self {
            Self::AddCampaign => key == key::CAMPAIGN_ADD,
            Self::Library => key.starts_with(key::LIBRARY_SOURCE),
            Self::Settings(form) => match form {
                SettingsForm::CampaignDetails => key.starts_with(key::CAMPAIGN_DETAILS),
                SettingsForm::Recording => key == key::RECORDING,
                SettingsForm::Packages => key == key::PACKAGE_CHOICES,
                SettingsForm::RunSettings | SettingsForm::CombatFolder(_) => {
                    key == key::RUN_SETTINGS
                }
                SettingsForm::SessionFolder => key == key::SESSION_FOLDER,
            },
            Self::Session(Session::Form) => key == key::SESSION_FORM,
            Self::Session(Session::NewTemplate) => key == key::SESSION_TEMPLATE,
            Self::Session(Session::Scene) => key == key::SESSION_SCENES,
            Self::WorldNpc => key == key::WORLD_NPC,
            Self::LookupNpc => key == key::LOOKUP_NPC,
            Self::World(_) => key == key::WORLD_READER,
            Self::Lookup(_) => key == key::LOOKUP_READER,
            Self::Character => key == key::PARTY_CHARACTER,
            Self::WorldRepair => key == key::WORLD_REPAIRS,
            Self::CampaignRepair => key == key::PACKAGE_REPAIRS,
            Self::EncounterDraft => key == key::ENCOUNTERS,
            Self::Session(Session::Note | Session::Template)
            | Self::SessionFiles
            | Self::Entry
            | Self::Packages
            | Self::RecordingKey
            | Self::Run
            | Self::Sync { .. }
            | Self::Timeline
            | Self::PartyAction
            | Self::PartyInventory
            | Self::PartySync
            | Self::Recovery
            | Self::Background => false,
        }
    }
}

pub(super) fn matches_key(name: &str, key: &str) -> bool {
    key == name || (name.ends_with('/') && key.starts_with(name))
}

impl Splat {
    pub(crate) fn check_recovery(&self, items: &mut Vec<(String, CloseWork)>) {
        for file in self.recovery.files() {
            if let Some((error,writing)) = file.failure() {
                if file.drafts.changed() && file.drafts.is_open(key::CAMPAIGN_ADD) {
                    items.push((
                        "The new campaign name or folder is not saved.".to_owned(),
                        CloseWork::AddCampaign,
                    ));
                }
                if (file.drafts.changed() || writing)
                    && (file.drafts.open_keys().next().is_none()
                        || file
                            .drafts
                            .open_keys()
                            .any(|key| !items.iter().any(|(_, work)| work.owns(key))))
                    || file.drafts.invalid()
                {
                    items.push((error.to_owned(), CloseWork::Recovery));
                }
                continue;
            }
            items.retain(|(_, work)| {
                use crate::world::texts::Place;
                let direct = match work {
                    CloseWork::World(id) => {
                        self.world_page.reader.texts().unsaved_at(*id, Place::World)
                    }
                    CloseWork::Lookup(id) => {
                        self.lookup.reader.texts().unsaved_at(*id, Place::Lookup)
                    }
                    _ => false,
                };
                direct || !file.drafts.open_keys().any(|key| work.owns(key))
            });
        }
    }
}

impl Splat {
    pub(crate) fn can_save_on_close(&self, items: &[(String, CloseWork)]) -> bool {
        !items.is_empty()
            && items.iter().all(|(_, work)| match work {
                CloseWork::Library => self.library.can_save_and_close(),
                CloseWork::Session(item) => self.sessions.can_save_on_close(*item),
                _ => false,
            })
    }

    /// Check again at the press. A failed write leaves the window open and the
    /// prompt reads the remaining work on its next draw.
    pub(crate) fn save_for_close(&mut self) -> bool {
        let items = self.unsaved_items();
        if !self.can_save_on_close(&items) {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Library))
            && !self.library.save_for_close()
        {
            return false;
        }
        if items
            .iter()
            .any(|(_, work)| matches!(work, CloseWork::Session(_)))
            && !self.sessions.save_for_close(items.iter().any(|(_, work)| {
                matches!(work, CloseWork::Session(sessions::page::CloseWork::Form))
            }))
        {
            return false;
        }
        true
    }
}
/// The rail and Keep editing lead to the same reader, note or form.
pub(in crate::gui) fn resume(root: &mut SplatRoot, work: CloseWork) {
    let app = &mut root.app;
    match work {
        CloseWork::AddCampaign => {
            app.campaigns.focus_add();
            app.settings_tab = SettingsTab::Account;
            app.page = Page::Settings;
        }
        CloseWork::Entry => {
            app.page = Page::Library;
            app.library.open_new_entry();
        }
        CloseWork::Packages => {
            app.page = Page::Library;
            if !app.library.forms().0 {
                app.library.toggle_package_form();
            }
        }
        CloseWork::Library => {
            app.page = Page::Library;
            app.library.refocus_draft();
        }
        CloseWork::Settings(crate::SettingsForm::Recording) | CloseWork::RecordingKey => {
            app.open_tab(crate::SettingsForm::Recording.place());
            if app.processing.key_close_warning().is_some() {
                app.processing.clear_focus();
                root.pages.settings.recording.resume_key();
            }
        }
        CloseWork::Settings(form) => {
            app.open_tab(form.place());
        }
        CloseWork::Session(item) => {
            app.page = Page::Sessions;
            app.sessions.keep_editing(item);
            root.pages.sessions.focus_template = app.sessions.gv_templates_shown();
        }
        CloseWork::WorldNpc => {
            app.page = Page::World;
            app.world_page.open_held();
        }
        CloseWork::World(id) => {
            app.page = Page::World;
            app.world_page.press_note(id);
        }
        CloseWork::LookupNpc => {
            app.notes_give_way();
            app.lookup.show_generated();
        }
        CloseWork::Lookup(id) => app.open_in_lookup(id),
        CloseWork::CampaignRepair => {
            let path = app
                .campaign_content
                .dirty_repairs()
                .next()
                .map(str::to_owned);
            if let Some(path) = path {
                resume_campaign_repair(root, &path);
            }
        }
        CloseWork::WorldRepair => {
            let path = app.world_page.dirty_repairs().next().map(str::to_owned);
            if let Some(path) = path {
                resume_repair(root, &path);
            }
        }
        CloseWork::EncounterDraft => {
            app.page = Page::Encounters;
            app.encounters.refocus_draft();
        }
        CloseWork::Timeline => app.page = Page::Timeline,
        CloseWork::SessionFiles => app.page = Page::Sessions,
        CloseWork::Run | CloseWork::Sync { .. } => app.page = Page::Run,
        CloseWork::Character | CloseWork::PartyInventory | CloseWork::PartyAction => {
            app.page = Page::Party
        }
        CloseWork::PartySync => pages::party::review_changes(root),
        CloseWork::Background | CloseWork::Recovery => {}
    }
}

pub(in crate::gui) fn resume_campaign_repair(root: &mut SplatRoot, path: &str) {
    if root
        .app
        .campaign_content
        .dirty_repairs()
        .any(|held| held == path)
    {
        root.app.page = Page::Campaign;
        root.app.set_campaign_tab(crate::CampaignTab::Packages);
        root.pages.campaigns.repairs_open.insert(path.to_owned());
        root.pages.campaigns.focus_repair = Some(path.to_owned());
    }
}

pub(in crate::gui) fn resume_repair(root: &mut SplatRoot, path: &str) {
    let app = &mut root.app;
    if let Some(campaign) = app.campaigns.active_campaign()
        && app.world_page.dirty_repairs().any(|held| held == path)
    {
        app.page = Page::World;
        app.world_page.press_repair(&campaign, path);
    }
}
