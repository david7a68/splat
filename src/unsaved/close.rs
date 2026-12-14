use super::*;
use crate::CloseState;
use uuid::Uuid;
/// Only a decision on the current prompt can retire fallback copies. No
/// approval follows a campaign switch or a change of warnings during Apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseReview {
    opening: crate::design::memo::Revision,
    campaign: Option<Uuid>,
    items: Vec<(String, CloseWork)>,
    saved_party: bool,
}

impl CloseReview {
    pub fn read(app: &Splat) -> Option<Self> {
        let CloseState::Prompt(opening) = app.close_state else {
            return None;
        };
        let items = app.unsaved_items();
        let saved_party = app.recovery.campaign_saved()
            && items
                .iter()
                .any(|(_, work)| matches!(work, CloseWork::PartySync));
        Some(Self {
            opening,
            campaign: app.campaigns.active_id(),
            items,
            saved_party,
        })
    }

    pub fn items(&self) -> &[(String, CloseWork)] {
        &self.items
    }

    pub fn saved_party(&self) -> bool {
        self.saved_party
    }

    pub fn resume(&self) -> Option<CloseWork> {
        self.items
            .iter()
            .map(|(_, work)| *work)
            .find(|work| work.loses_on_close(self.saved_party))
            .or_else(|| self.items.first().map(|(_, work)| *work))
    }

    pub fn current(&self, app: &Splat) -> bool {
        !self.items.is_empty() && Self::read(app).as_ref() == Some(self)
    }

    /// Only the wait itself can supply an approval. A cancelled wait and
    /// a stale button have no way to revive an earlier close decision.
    pub fn finish_wait(app: &mut Splat) -> bool {
        let CloseState::AfterApply(saved) = &mut app.close_state else {
            return false;
        };
        let Some(review) = saved.take() else {
            app.close_state = CloseState::Open;
            return false;
        };
        app.close_state = CloseState::Prompt(review.opening);
        review.discard(app)
    }

    pub fn discard(&self, app: &mut Splat) -> bool {
        if !self.current(app) {
            return false;
        }
        if app.campaign_content.applying() {
            app.close_state = CloseState::AfterApply(Some(Box::new(self.clone())));
            return false;
        }
        app.recovery.discard_failed_writes(&self.items);
        true
    }
}

impl CloseWork {
    pub(crate) fn place(self) -> Option<&'static str> {
        Some(match self {
            Self::AddCampaign => "Add campaign in Settings",
            Self::Entry | Self::Packages | Self::Library => "Library",
            Self::Settings(form) => form.place().page().name(),
            Self::RecordingKey => crate::SettingsForm::Recording.place().page().name(),
            Self::Session(_) | Self::SessionFiles => Page::Sessions.name(),
            Self::WorldNpc | Self::World(_) | Self::WorldRepair => Page::World.name(),
            Self::LookupNpc | Self::Lookup(_) => "Lookup",
            Self::CampaignRepair => Page::Campaign.name(),
            Self::EncounterDraft => Page::Encounters.name(),
            Self::Timeline => Page::Timeline.name(),
            Self::Run | Self::Sync { .. } => Page::Run.name(),
            Self::Character | Self::PartyInventory | Self::PartyAction | Self::PartySync => {
                Page::Party.name()
            }
            Self::Background | Self::Recovery => return None,
        })
    }
}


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
pub(crate) fn resume(root: &mut SplatRoot, work: CloseWork) {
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

pub(crate) fn resume_campaign_repair(root: &mut SplatRoot, path: &str) {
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

pub(crate) fn resume_repair(root: &mut SplatRoot, path: &str) {
    let app = &mut root.app;
    if let Some(campaign) = app.campaigns.active_campaign()
        && app.world_page.dirty_repairs().any(|held| held == path)
    {
        app.page = Page::World;
        app.world_page.press_repair(&campaign, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_state::Store;
    #[test]
    fn character_recovery_only_clears_its_own_close_warning() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let campaign = Campaign::local(Uuid::from_u128(1), "First", dir.path().join("first"));
        let mut app = Splat::default();
        app.recovery.open(&store, Some(&campaign));
        let file = app.recovery.campaign.as_mut().unwrap();
        file.drafts.keep(key::PARTY_CHARACTER, Some("Ael"));
        file.save(None);
        assert!(app.recovery.campaign_saved());
        assert_eq!(app.recovery.status().unwrap().word, "Draft saved locally");
        let file = app.recovery.campaign.as_mut().unwrap();
        // Both editors are still open at the next checkpoint.
        file.drafts.unchanged(key::PARTY_CHARACTER);
        file.drafts.keep(key::WORLD_NPC, Some("Mae"));
        file.save(None);
        assert_eq!(app.recovery.status().unwrap().word, "Drafts saved locally");
        use CloseWork::{Background, Character, PartyAction, PartyInventory, PartySync};
        let mut items = vec![
            (String::new(), Character),
            (String::new(), PartyInventory),
            (String::new(), PartyAction),
            (String::new(), PartySync),
            (String::new(), Background),
        ];
        app.check_recovery(&mut items);
        assert!(matches!(
            items.as_slice(),
            [
                (_, PartyInventory),
                (_, PartyAction),
                (_, PartySync),
                (_, Background)
            ]
        ));
        assert!(!items.iter().any(|(_, work)| work.loses_on_close(true)));
        assert!(items.iter().any(|(_, work)| work.loses_on_close(false)));
        assert!(Character.loses_on_close(true));
        app.close_state = CloseState::Prompt(crate::design::memo::Revised::new(()).revision());
        let mut shown = CloseReview::read(&app).unwrap();
        shown.saved_party = true;
        shown.items = items;
        shown.items.push((String::new(), CloseWork::Timeline));
        assert!(
            matches!(shown.resume(), Some(CloseWork::Timeline)),
            "Keep editing leads to the draft at risk before a saved sheet"
        );
        assert!(
            !shown.current(&app),
            "a change in the warnings ends the decision"
        );
    }
}
