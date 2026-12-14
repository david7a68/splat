//! The campaign list's and form's acts and reads, free of any toolkit, for the GPUI pages
//! (`src/gui/pages/settings/`, `src/gui/pages/campaigns/`).
use super::{Campaigns, CopyTicket, FormKept, FormOwner, FormReason, folder_preview};
use crate::design::CreateReasons as _;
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
        self.end_discard();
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
        let label = self.campaign_label(&campaign);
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
                    let opened_label = opened.flatten().and_then(|id| {
                        self.labeled_campaigns()
                            .find(|(c, _)| c.id == id)
                            .map(|(_, label)| label)
                    });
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
        self.name = words.to_owned();
        if matches!(self.owner, FormOwner::Local)
            && self.all().is_empty()
            && (self.path.is_empty() || self.suggested_path)
        {
            self.suggest_folder();
        }
    }

    pub fn set_form_path(&mut self, words: &str) {
        if self.path == words && self.copy_ticket().is_some() {
            return;
        }
        self.end_copy_offer();
        self.path = words.to_owned();
        self.inspect_folder();
    }

    pub fn existing_name(&self) -> Option<&str> {
        self.folder.campaign().map(|c| c.name.as_str())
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
        folder_preview(&self.path)
    }

    /// `Browse…`: the folder the DM picks goes in the folder field.
    pub fn browse_folder(&mut self) {
        if let Some(path) = crate::hermetic::pick_folder() {
            self.set_form_path(&path.to_string_lossy());
        }
    }

    /// `Cancel`: the form closes; the add form's words come back after an edit.
    pub fn cancel_form(&mut self) {
        self.clear_form();
    }

    /// `Discard` in the details form: the saved name and folder come back, and the dropped draft
    /// is a kept result with its Undo.
    pub fn discard_details(&mut self) {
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

    /// An edit of the details form ends the discard's result.
    pub fn details_edited(&mut self) {
        if !self.details_unchanged() {
            self.end_discard();
        }
    }

    /// Report a failed Add or Save details in the campaign list.
    pub fn commit_form(&mut self) {
        if let Err(error) = self.save_form() {
            self.error = Some(error);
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
        self.error.as_deref()
    }

    /// `Add as a new campaign`, from the inline error or footer.
    pub fn register_copy_now(&mut self, ticket: CopyTicket) {
        if let Err(crate::design::results::ByTicket::Failed(error)) =
            self.register_campaign_copy(ticket)
        {
            self.error = Some(error);
        }
    }
}
