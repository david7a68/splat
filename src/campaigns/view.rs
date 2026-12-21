use super::{AddAction, Campaigns, Folder, FormOwner, Removal, folder_preview};
use crate::design::memo::Revised;
use crate::persistence::Campaign;
use uuid::Uuid;

impl Campaigns {
    pub fn writable(&self) -> bool {
        self.writable
    }

    pub fn list_lock<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        blocked.or((!self.writable).then_some("Reload valid campaign settings first."))
    }

    pub fn manifest_error(&self, id: Uuid) -> Option<&str> {
        self.manifest_errors.get(&id).map(String::as_str)
    }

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

    pub fn editing_active(&self) -> bool {
        self.editing()
            .is_some_and(|id| Some(id) == self.active_id())
    }

    pub fn import_open(&self) -> bool {
        matches!(self.owner, FormOwner::Import { .. })
    }

    pub fn start_edit(&mut self, campaign: &Campaign, focus: bool) {
        self.hold_form();
        self.owner = FormOwner::Details(campaign.id);
        self.focus_name = focus;
        let (name, path) = self.held_details.remove(&campaign.id).unwrap_or_default();
        self.name = name.unwrap_or_else(|| campaign.name.clone());
        self.path = path.unwrap_or_else(|| campaign.path.to_string_lossy().into_owned());
    }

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
        let baseline = |campaigns: &Self| campaigns.store.as_ref()?.baseline().map(<[u8]>::to_vec);
        let before = baseline(self);
        match self.persist(data) {
            Ok(()) => {
                if let (Some(before), Some(written)) = (before, baseline(self)) {
                    let opened_label = opened.flatten().and_then(|id| self.campaign_label(id));
                    let opened_words = opened_label
                        .map(|n| format!(" Opened “{n}”."))
                        .unwrap_or_default();
                    let removal = Removal {
                        campaign,
                        at,
                        opened,
                        before,
                        written,
                    };
                    self.acts.done(
                        id,
                        format!("Removed “{label}”. Folder kept.{opened_words}"),
                        format!("Undo remove {label}"),
                        move |page| {
                            let data = page.register_again(&removal)?;
                            page.saved(data);
                            Ok(())
                        },
                    );
                }
            }
            Err(error) => self.list_result(Some(error)),
        }
    }

    pub fn reload_from_disk(&mut self) {
        self.reload();
    }

    pub fn open_campaign(&mut self, id: Uuid) {
        self.select(Some(id));
    }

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
        if self.path == words && self.copy_offer().is_some() {
            return;
        }
        self.end_copy_offer();
        self.form_edited();
        self.path = words.to_owned();
        self.folder = Folder::Unchecked;
        self.suggested_path = false;
    }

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

    pub fn take_focus_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_name)
    }

    pub fn form_unchanged(&self) -> bool {
        self.details_unchanged()
    }

    pub fn form_reason_words(&self) -> Option<&'static str> {
        self.form_reason(self.details_unchanged())
    }

    pub fn form_preview(&self) -> Option<String> {
        (self.add_action() == AddAction::Add)
            .then(|| folder_preview(&self.path))
            .flatten()
    }

    pub fn browse_folder(&mut self) -> bool {
        if let Some(path) = crate::hermetic::pick_folder() {
            self.set_form_path(&path.to_string_lossy());
            return true;
        }
        false
    }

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

    pub fn discard_details(&mut self) {
        self.form_error = None;
        if let Some(saved) = self
            .data
            .campaigns
            .iter()
            .find(|c| Some(c.id) == self.editing())
        {
            let id = saved.id;
            let (name, path) = (self.name.clone(), self.path.clone());
            self.details.done(
                id,
                "Discarded the campaign details draft.",
                "Undo discard of Campaign details",
                move |page| {
                    if page.editing() != Some(id) {
                        return Err("Open the campaign details first.".into());
                    }
                    page.name.clone_from(&name);
                    page.path.clone_from(&path);
                    Ok(())
                },
            );
            self.name = saved.name.clone();
            self.path = saved.path.to_string_lossy().into_owned();
        }
    }

    fn form_edited(&mut self) {
        if self.copy_offer().is_none() {
            self.form_error = None;
        }
        match self.owner {
            FormOwner::Details(id) => self.details.changed(id),
            FormOwner::Local => self.cleared = None,
            FormOwner::Import { .. } => {}
        }
    }

    pub fn commit_form(&mut self) -> Option<Campaign> {
        match self.save_form() {
            Ok(link) => link,
            Err(error) => {
                self.form_error = Some(error);
                None
            }
        }
    }

    pub fn set_form_open(&mut self, open: bool) {
        if !open {
            self.end_copy_offer();
        }
        self.form_open = open;
    }

    pub fn error(&self) -> Option<&str> {
        self.folder_error().or(self.error.as_deref())
    }

    pub fn register_copy_now(&mut self, offer: crate::design::memo::Revision) {
        if self.copy_offer() == Some(offer)
            && let Err(error) = self.write_campaign_copy()
        {
            self.form_error = Some(error);
        }
    }
}
