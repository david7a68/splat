//! The campaign list's and form's acts and reads, free of any toolkit, for the GPUI pages
//! (`src/gui/pages/settings/`, `src/gui/pages/campaigns/`).
use super::{
    AddAction, Campaigns, CopyTicket, Folder, FormKept, FormOwner, FormReason, folder_preview,
};
use crate::design::{CreateReasons as _, memo::Revised};
use crate::persistence::Campaign;
use uuid::Uuid;

impl Campaigns {
    /// The settings could be read and may be saved.
    pub fn writable(&self) -> bool {
        self.writable
    }

    /// Why the list's controls wait: the page's lock, else unreadable settings.
    pub fn list_lock<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        blocked.or((!self.writable).then_some("Reload valid campaign settings first."))
    }

    /// The manifest error of one campaign, said on its row.
    pub fn manifest_error(&self, id: Uuid) -> Option<&str> {
        self.manifest_errors.get(&id).map(String::as_str)
    }

    /// The campaign whose details form is open.
    pub fn editing(&self) -> Option<Uuid> {
        match self.owner {
            FormOwner::Details(id) => Some(id),
            FormOwner::Local | FormOwner::Import { .. } => None,
        }
    }

    pub fn details_action(&self, id: Uuid) -> &'static str {
        if self.held_details.contains_key(&id) {
            "Resume details"
        } else {
            "Edit details"
        }
    }

    pub fn details_pending(&self) -> bool {
        self.details_edits().is_some()
            || (!self.held_details.is_empty()
                && self
                    .all()
                    .iter()
                    .any(|c| self.held_details.contains_key(&c.id)))
    }

    /// Only the active campaign's details belong on Link and folder.
    pub fn editing_active(&self) -> bool {
        self.editing()
            .is_some_and(|id| Some(id) == self.active_id())
    }

    /// The import form is open (for any remote campaign).
    pub fn import_open(&self) -> bool {
        matches!(self.owner, FormOwner::Import { .. })
    }

    /// Resume this campaign's edits over its latest saved values. On Link and folder,
    /// the name field takes the keyboard.
    pub fn start_edit(&mut self, campaign: &Campaign, focus: bool) {
        self.hold_form();
        self.owner = FormOwner::Details(campaign.id);
        self.focus_name = focus;
        let (name, path) = self.held_details.remove(&campaign.id).unwrap_or_default();
        self.name = name.unwrap_or_else(|| campaign.name.clone());
        self.path = path.unwrap_or_else(|| campaign.path.to_string_lossy().into_owned());
    }

    /// `Remove from Splat`: Splat forgets the campaign; its folder stays. When it was open,
    /// the first campaign left opens in its place. The result says so, with Undo.
    pub fn remove_from_splat(&mut self, id: Uuid) {
        let mut data = self.data.clone();
        let Some(at) = data.campaigns.iter().position(|c| c.id == id) else {
            return;
        };
        let campaign = data.campaigns.remove(at);
        let label = self
            .campaign_label(id)
            .unwrap_or_else(|| campaign.name.clone());
        let opened = (data.active_campaign_id == Some(id)).then(|| {
            data.active_campaign_id = data.campaigns.first().map(|c| c.id);
            data.active_campaign_id
        });
        let before = self
            .store
            .as_ref()
            .and_then(|store| store.baseline())
            .map(<[u8]>::to_vec);
        match self.persist(data) {
            Ok(()) => {
                let written = self
                    .store
                    .as_ref()
                    .and_then(|store| store.baseline())
                    .map(<[u8]>::to_vec);
                if let (Some(before), Some(written)) = (before, written) {
                    let opened_label = opened.flatten().and_then(|id| self.campaign_label(id));
                    self.results.record(FormKept::Removed(super::Removal {
                        campaign,
                        label,
                        opened_label,
                        at,
                        opened,
                        before,
                        written,
                    }));
                }
            }
            Err(error) => self.list_result(Some(error)),
        }
    }

    /// `Reload from disk`.
    pub fn reload_from_disk(&mut self) {
        self.reload();
    }

    /// `Open` on a row: the campaign becomes the active one.
    pub fn open_campaign(&mut self, id: Uuid) {
        self.select(Some(id));
    }

    /// The form's name and folder as typed.
    pub fn form_words(&self) -> (&str, &str) {
        (&self.name, &self.path)
    }

    pub fn set_form_name(&mut self, words: &str) {
        self.form_edited();
        self.name = words.to_owned();
        if matches!(self.owner, FormOwner::Local) && (self.path.is_empty() || self.suggested_path) {
            self.suggest_folder();
        }
    }

    pub fn set_form_path(&mut self, words: &str) {
        if self.path == words && self.copy_ticket().is_some() {
            return;
        }
        self.end_copy_offer();
        self.form_edited();
        self.path = words.to_owned();
        self.folder = Folder::Unchecked;
        self.suggested_path = false;
    }

    /// Only opening an unlinked folder from an import also changes its link.
    pub fn open_link(&self) -> Option<&str> {
        match &self.owner {
            FormOwner::Import { name, .. }
                if self.folder.campaign()?.dndbeyond_campaign_id.is_none() =>
            {
                Some(name)
            }
            _ => None,
        }
    }

    pub fn existing_name(&self) -> Option<&str> {
        match &self.folder {
            Folder::Open(campaign) => Some(&campaign.name),
            _ => None,
        }
    }

    /// The name field asked for the keyboard (once).
    pub fn take_focus_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_name)
    }

    /// The details form holds the saved name and folder.
    pub fn form_unchanged(&self) -> bool {
        self.details_unchanged()
    }

    /// What the form's Add or Save waits for, in words.
    pub fn form_reason_words(&self) -> Option<&'static str> {
        self.form_reason(self.details_unchanged())
            .map(FormReason::words)
    }

    /// `Will create /home/…/Salt Road`: the folder the add form makes, whole, while it does not
    /// exist yet.
    pub fn form_preview(&self) -> Option<String> {
        (self.add_action() == AddAction::Add)
            .then(|| folder_preview(&self.path))
            .flatten()
    }

    /// `Browse…`: the folder the DM picks goes in the folder field.
    pub fn browse_folder(&mut self) -> bool {
        if let Some(path) = crate::hermetic::pick_folder() {
            self.set_form_path(&path.to_string_lossy());
            return true;
        }
        false
    }

    /// `Cancel`: the form closes; the add form's words come back after an edit.
    pub fn cancel_form(&mut self) {
        let local = matches!(self.owner, FormOwner::Local)
            && (!self.name.is_empty() || !self.path.is_empty());
        let cleared = local.then(|| {
            Revised::new((
                std::mem::take(&mut self.name),
                std::mem::take(&mut self.path),
                self.suggested_path,
            ))
        });
        self.clear_form();
        if local {
            self.cleared = cleared;
        }
    }

    pub fn clear_ticket(&self) -> Option<crate::design::memo::Revision> {
        self.cleared.as_ref().map(Revised::revision)
    }

    pub fn undo_clear(&mut self, ticket: crate::design::memo::Revision) {
        if matches!(self.owner, FormOwner::Local)
            && let Some(fields) = self.cleared.take_if(|fields| fields.revision() == ticket)
        {
            let (name, path, suggested) = (*fields).clone();
            self.name = name;
            self.path = path;
            self.folder = Folder::Unchecked;
            self.suggested_path = suggested;
            self.focus_name = true;
        }
    }

    /// `Discard` in the details form: the saved name and folder come back, and the dropped draft
    /// is a kept result with its Undo.
    pub fn discard_details(&mut self) {
        self.form_error = None;
        if let Some(saved) = self
            .data
            .campaigns
            .iter()
            .find(|c| Some(c.id) == self.editing())
        {
            self.results.record(FormKept::Discarded {
                campaign: saved.id,
                name: self.name.clone(),
                path: self.path.clone(),
            });
            self.name = saved.name.clone();
            self.path = saved.path.to_string_lossy().into_owned();
        }
    }

    fn form_edited(&mut self) {
        if self.copy_ticket().is_none() {
            self.form_error = None;
        }
        match self.owner {
            FormOwner::Details(id) => self
                .results
                .owner_changed(&super::FormResult::Discarded(id)),
            FormOwner::Local => self.cleared = None,
            FormOwner::Import { .. } => {}
        }
    }

    /// A successful “Open and link” returns the prior local campaign for Undo.
    pub fn commit_form(&mut self) -> Option<Campaign> {
        match self.save_form() {
            Ok(link) => link,
            Err(error) => {
                self.form_error = Some(error);
                None
            }
        }
    }

    /// Whether the add form is open, as the page that draws it says (`form_open`).
    pub fn set_form_open(&mut self, open: bool) {
        if !open {
            self.end_copy_offer();
        }
        self.form_open = open;
    }

    /// The list's or the form's error.
    pub fn error(&self) -> Option<&str> {
        self.folder_error().or(self.error.as_deref())
    }

    /// `Add as a new campaign`, from the inline error or footer.
    pub fn register_copy_now(&mut self, ticket: CopyTicket) {
        if let Err(crate::design::results::ByTicket::Failed(error)) =
            self.register_campaign_copy(ticket)
        {
            self.form_error = Some(error);
        }
    }
}
