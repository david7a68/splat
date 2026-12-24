use crate::{
    content_workspace::{CampaignDocument, ManifestWrite, PackageCopy},
    design,
    persistence::{Campaign, FolderKind, Module, Store, UserData},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
};
use uuid::Uuid;

#[derive(Clone, Default, PartialEq)]
struct Fields {
    name: String,
    path: String,
    /// The name that the file or D&D Beyond gave. Another name in the field is the DM's.
    given: String,
    suggested: bool,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
enum FormOwner {
    #[default]
    Local,
    Details(Uuid),
    Import(String),
}

#[derive(Default)]
enum Folder {
    #[default]
    Unchecked,
    Checking(mpsc::Receiver<Result<Option<Campaign>, String>>),
    New,
    Open(Campaign),
    /// The campaign is in Splat with another folder: this one can become a new campaign.
    Copy(Campaign),
}

impl Folder {
    fn campaign(&self) -> Option<&Campaign> {
        match self {
            Self::Open(campaign) | Self::Copy(campaign) => Some(campaign),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddAction {
    Add,
    Open,
    Link,
}

impl AddAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Add => "Create campaign",
            Self::Open => "Open campaign",
            Self::Link => "Open and link",
        }
    }
}

/// A campaign as Splat held it, the name that its file gives, and the file with its words.
type NameRead = (Campaign, String, (String, String));

#[derive(Default)]
pub struct Campaigns {
    store: Option<Store>,
    data: UserData,
    /// The settings file was read, so a save keeps what it holds.
    pub writable: bool,
    error: Option<String>,
    form_error: Option<String>,
    pub switch_error: Option<String>,
    manifest_errors: HashMap<Uuid, String>,
    /// The path and words of each manifest as Splat last read them.
    held_manifests: std::cell::RefCell<HashMap<Uuid, (String, String)>>,
    names_due: bool,
    /// The files that are read for their names. A slow drive holds only its own campaign.
    names: HashMap<Uuid, mpsc::Receiver<Option<NameRead>>>,
    /// The campaign whose package choices are not saved.
    pub selection_draft: Option<Uuid>,
    owner: FormOwner,
    fields: Fields,
    /// The unfinished forms that are not on screen.
    held: HashMap<FormOwner, Fields>,
    folder: Folder,
    /// The DM asked for this act before Splat knew the folder. Another answer needs another press.
    asked: Option<AddAction>,
    pub focus_name: bool,
    pub form_open: bool,
    pub acts: design::Acts<Self>,
    pub forms: design::Acts<Self>,
    pub links: design::Acts<Self>,
    pub packages: design::Acts<Self>,
    pub package_refresh: Option<PathBuf>,
    /// The campaign that the form opened, until another one is open.
    pub added: Option<Uuid>,
}

pub fn folder_labels<'a>(
    folders: impl Iterator<Item = (&'a str, &'a Path)> + Clone + 'a,
) -> impl Iterator<Item = String> + 'a {
    let candidates = folders.clone().map(|(name, path)| {
        path.ancestors()
            .map(move |prefix| (name, path.strip_prefix(prefix).unwrap()))
    });
    let mut counts = HashMap::new();
    for key in candidates.clone().flatten() {
        *counts.entry(key).or_insert(0) += 1;
    }
    folders
        .zip(candidates)
        .map(
            move |((name, _), mut choices)| match choices.find(|key| counts[key] == 1) {
                Some((_, suffix)) if !suffix.as_os_str().is_empty() => {
                    format!("{name} · {}", suffix.display())
                }
                _ => name.to_owned(),
            },
        )
}

impl Campaigns {
    pub fn user() -> Self {
        match Store::user() {
            Ok(store) => Self::open(store),
            Err(error) => Self {
                error: Some(error),
                ..Default::default()
            },
        }
    }

    fn open(store: Store) -> Self {
        let mut campaigns = Self {
            store: Some(store),
            ..Default::default()
        };
        campaigns.reload_from_disk();
        campaigns
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn at(path: PathBuf) -> Self {
        Self::open(Store::at(path))
    }

    pub fn all(&self) -> &[Campaign] {
        &self.data.campaigns
    }

    pub fn campaign(&self, id: Uuid) -> Option<&Campaign> {
        self.all().iter().find(|c| c.id == id)
    }

    pub fn active_id(&self) -> Option<Uuid> {
        self.data.active_campaign_id.filter(|_| self.writable)
    }

    pub fn active_campaign(&self) -> Option<Campaign> {
        self.campaign(self.active_id()?).cloned()
    }

    pub fn labeled_campaigns(&self) -> impl Iterator<Item = (&Campaign, String)> {
        let folders = self.all().iter();
        self.all().iter().zip(folder_labels(
            folders.map(|c| (c.name.as_str(), c.path.as_path())),
        ))
    }

    pub fn campaign_label(&self, id: Uuid) -> Option<String> {
        let mut labels = self.labeled_campaigns();
        labels.find(|(c, _)| c.id == id).map(|(_, label)| label)
    }

    pub fn labeled_packages(&self) -> impl Iterator<Item = (&Module, String)> {
        let folders = self.modules().iter();
        self.modules().iter().zip(folder_labels(
            folders.map(|m| (m.name.as_str(), m.path.as_path())),
        ))
    }

    pub fn switcher_label(&self) -> &str {
        let open = self.data.active_campaign_id;
        match open.and_then(|id| self.campaign(id)) {
            Some(campaign) => &campaign.name,
            None if self.all().is_empty() => "No campaign",
            None => "Open a campaign",
        }
    }

    /// Why the list cannot change: `blocked`, or settings that Splat could not read.
    pub fn lock<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        let unread =
            (!self.writable).then_some("Reload valid campaign settings in Settings first.");
        unread.or(blocked)
    }

    pub fn error(&self) -> Option<&str> {
        self.form_error.as_deref().or(self.error.as_deref())
    }

    pub fn manifest_error(&self, id: Uuid) -> Option<&str> {
        self.manifest_errors.get(&id).map(String::as_str)
    }

    pub fn editing(&self) -> Option<Uuid> {
        match self.owner {
            FormOwner::Details(id) => Some(id),
            _ => None,
        }
    }

    pub fn editing_active(&self) -> bool {
        self.editing()
            .is_some_and(|id| Some(id) == self.active_id())
    }

    pub fn import_id(&self) -> Option<&str> {
        match &self.owner {
            FormOwner::Import(id) => Some(id),
            _ => None,
        }
    }

    pub fn import_open(&self) -> bool {
        self.import_id().is_some()
    }

    pub fn details_action(&self, id: Uuid) -> &'static str {
        if self.held.contains_key(&FormOwner::Details(id)) {
            "Resume details"
        } else {
            "Edit details"
        }
    }

    pub fn details_pending(&self) -> bool {
        self.editing().is_some() && !self.form_unchanged()
            || self.held.keys().any(
                |owner| matches!(owner, FormOwner::Details(id) if self.campaign(*id).is_some()),
            )
    }

    /// Hold the words of the open form, and show the form of `owner` with the words it had.
    fn show_form(&mut self, owner: FormOwner) {
        let edited = self.edited();
        let mut fields = std::mem::take(&mut self.fields);
        if let Some((name, path)) = edited {
            // An empty field follows the saved value when the form comes back.
            if !name {
                fields.name.clear();
            }
            if !path {
                fields.path.clear();
            }
        }
        let old = std::mem::replace(&mut self.owner, owner);
        if !(fields.name.is_empty() && fields.path.is_empty()) {
            self.held.insert(old, fields);
        }
        self.fields = self.held.remove(&self.owner).unwrap_or_default();
        self.folder = Folder::Unchecked;
        self.asked = None;
        self.form_error = None;
    }

    pub fn begin_import(&mut self, id: &str, name: &str) {
        self.show_form(FormOwner::Import(id.to_owned()));
        self.focus_name = true;
        let given = std::mem::replace(&mut self.fields.given, name.to_owned());
        if self.fields.name == given && given != name {
            self.fields.name = name.to_owned();
            if self.fields.path.is_empty() || self.fields.suggested {
                self.suggest_folder();
            }
        }
    }

    pub fn start_edit(&mut self, campaign: &Campaign, focus: bool) {
        self.show_form(FormOwner::Details(campaign.id));
        self.focus_name = focus;
        if self.fields.name.is_empty() {
            self.fields.name.clone_from(&campaign.name);
            self.fields.given.clone_from(&campaign.name);
        }
        if self.fields.path.is_empty() {
            self.fields.path = campaign.path.to_string_lossy().into_owned();
        }
    }

    pub fn focus_add(&mut self) {
        if self.owner != FormOwner::Local {
            self.show_form(FormOwner::Local);
        }
        self.form_open = true;
        self.focus_name = true;
    }

    /// Leave details or an import with its edits held for the next visit.
    pub fn leave_form(&mut self) {
        if self.owner == FormOwner::Local {
            self.form_open = false;
            self.asked = None;
        } else {
            self.show_form(FormOwner::Local);
        }
    }

    pub(crate) fn pause_import(&mut self) {
        if self.import_open() {
            self.leave_form();
        }
    }

    fn close_form(&mut self) {
        self.fields = Fields::default();
        self.show_form(FormOwner::Local);
    }

    pub fn cancel_form(&mut self) {
        let words = std::mem::take(&mut self.fields);
        if self.owner == FormOwner::Local && words != Fields::default() {
            self.forms.done(
                "local",
                "Cleared the campaign name and folder.",
                "Undo clear",
                move |page| {
                    if page.owner != FormOwner::Local || page.fields != Fields::default() {
                        return Err("Open an empty new campaign form first.".into());
                    }
                    page.form_open = true;
                    page.fields = words.clone();
                    page.focus_name = true;
                    Ok(())
                },
            );
        }
        self.close_form();
    }

    pub fn discard_details(&mut self) {
        let Some(id) = self.editing() else { return };
        let Some(saved) = self.campaign(id).cloned() else {
            return;
        };
        let draft = std::mem::take(&mut self.fields);
        self.start_edit(&saved, false);
        self.forms.done(
            id,
            "Discarded the campaign details draft.",
            "Undo discard of Campaign details",
            move |page| {
                if page.editing() != Some(id) {
                    return Err("Open the campaign details first.".into());
                }
                page.fields = draft.clone();
                Ok(())
            },
        );
    }

    pub fn form_words(&self) -> (&str, &str) {
        (&self.fields.name, &self.fields.path)
    }

    fn form_edited(&mut self) {
        self.asked = None;
        match self.owner {
            FormOwner::Details(id) => self.forms.changed(id),
            FormOwner::Local => self.forms.changed("local"),
            FormOwner::Import(_) => {}
        }
    }

    pub fn set_form_name(&mut self, words: &str) {
        self.form_edited();
        if !self.copy_offer() {
            self.form_error = None;
        }
        self.fields.name = words.to_owned();
        if self.owner == FormOwner::Local && (self.fields.path.is_empty() || self.fields.suggested)
        {
            self.suggest_folder();
        }
    }

    pub fn set_form_path(&mut self, words: &str) {
        if self.fields.path == words {
            return;
        }
        self.form_edited();
        self.form_error = None;
        self.fields.path = words.to_owned();
        self.fields.suggested = false;
        self.folder = Folder::Unchecked;
    }

    pub fn browse_folder(&mut self) -> bool {
        let picked = crate::hermetic::pick_folder(None);
        if let Some(path) = &picked {
            self.set_form_path(&path.to_string_lossy());
        }
        picked.is_some()
    }

    fn suggest_folder(&mut self) {
        let name = self.fields.name.trim();
        if name.is_empty() || matches!(name, "." | "..") {
            if self.fields.suggested {
                self.fields.path.clear();
            }
            return;
        }
        let first = self.all().first();
        let parent = first
            .and_then(|campaign| campaign.path.parent())
            .map(PathBuf::from)
            .or_else(|| crate::hermetic::documents().map(|documents| documents.join("Splat")));
        if let Some(parent) = parent {
            let safe = name.replace(['/', '\\', ':'], "-");
            let mut candidate = parent.join(&safe);
            let mut suffix = 2;
            while candidate.exists() {
                candidate = parent.join(format!("{safe} {suffix}"));
                suffix += 1;
            }
            self.fields.path = candidate.to_string_lossy().into_owned();
            self.fields.suggested = true;
            self.folder = Folder::New;
        }
    }

    pub fn add_action(&self) -> AddAction {
        match self.folder {
            Folder::Open(_) if self.open_link().is_some() => AddAction::Link,
            Folder::Open(_) | Folder::Copy(_) => AddAction::Open,
            Folder::Unchecked | Folder::Checking(_) | Folder::New => AddAction::Add,
        }
    }

    /// The DM typed a folder, and Splat has not read it.
    fn folder_unread(&self) -> bool {
        self.editing().is_none()
            && matches!(self.folder, Folder::Unchecked)
            && !self.fields.suggested
            && Path::new(self.fields.path.trim()).is_absolute()
    }

    /// Do this when the folder is read, if the folder allows it. False: the folder is known now.
    pub fn ask_when_read(
        &mut self,
        action: AddAction,
        ctx: &crate::state_context::StateContext,
    ) -> bool {
        self.inspect_folder(ctx);
        let waits = matches!(self.folder, Folder::Checking(_));
        self.asked = waits.then_some(action);
        waits
    }

    pub fn inspect_folder(&mut self, ctx: &crate::state_context::StateContext) {
        if !self.folder_unread() {
            return;
        }
        self.form_error = None;
        let path = PathBuf::from(self.fields.path.trim());
        self.folder = Folder::Checking(ctx.background(move || {
            if matches!(path.try_exists(), Ok(false)) {
                return Ok(None);
            }
            discover_folder(&path)
        }));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn checking_folder(&self) -> bool {
        matches!(self.folder, Folder::Checking(_))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_folder(&mut self) {
        if let Folder::Checking(job) = &self.folder {
            let result = job.recv().unwrap();
            self.folder_checked(result);
        }
    }

    /// True: the folder is read, and the act that waited for it can go on.
    pub fn poll_folder(&mut self) -> bool {
        if let Folder::Checking(job) = &self.folder {
            match job.try_recv() {
                Ok(result) => self.folder_checked(result),
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.folder_checked(Err("The folder check stopped. Try again.".into()));
                }
            }
        }
        let read = !matches!(self.folder, Folder::Unchecked);
        self.asked
            .take()
            .is_some_and(|action| read && action == self.add_action())
    }

    fn folder_checked(&mut self, result: Result<Option<Campaign>, String>) {
        self.fields.suggested = false;
        self.folder = Folder::Unchecked;
        match result {
            Ok(Some(campaign)) if self.linked_elsewhere(&campaign) => {
                self.form_error = Some(OTHER_LINK.into());
            }
            Ok(Some(campaign)) => self.folder = Folder::Open(campaign),
            Ok(None) => self.folder = Folder::New,
            Err(error) => self.form_error = Some(error),
        }
    }

    /// The form imports one D&D Beyond campaign, and `campaign` is linked to another.
    fn linked_elsewhere(&self, campaign: &Campaign) -> bool {
        self.import_id()
            .is_some_and(|id| campaign.dndbeyond_campaign_id.is_some() && !links_to(campaign, id))
    }

    /// The D&D Beyond campaign that opening the checked folder links it to.
    pub fn open_link(&self) -> Option<&str> {
        let unlinked = self.folder.campaign()?.dndbeyond_campaign_id.is_none();
        (self.import_open() && unlinked).then_some(self.fields.given.as_str())
    }

    pub fn existing_name(&self) -> Option<&str> {
        match &self.folder {
            Folder::Open(campaign) => Some(&campaign.name),
            _ => None,
        }
    }

    pub fn copy_offer(&self) -> bool {
        matches!(self.folder, Folder::Copy(_))
    }

    /// What Splat found in the folder, or what it does with it.
    pub fn folder_words(&self) -> Option<String> {
        let path = Path::new(self.fields.path.trim());
        Some(match &self.folder {
            Folder::Checking(_) => "Reading the folder…".into(),
            Folder::Open(campaign) => match self.open_link() {
                Some(remote) => format!(
                    "This folder has a campaign: {}. Splat links it to “{remote}” on D&D Beyond.",
                    campaign.name
                ),
                None => format!("This folder has a campaign: {}.", campaign.name),
            },
            Folder::Copy(_) => return None,
            Folder::Unchecked if !self.fields.suggested => return None,
            Folder::Unchecked | Folder::New if !path.is_absolute() => return None,
            Folder::Unchecked | Folder::New => match path.exists() {
                true => "Splat will use this folder.".into(),
                false => "Splat will make this folder.".into(),
            },
        })
    }

    /// Another campaign has the name that the form gives.
    pub fn name_in_use(&self) -> Option<String> {
        if self.existing_name().is_some() {
            return None;
        }
        let name = self.fields.name.trim();
        let mut others = self.all().iter().filter(|c| Some(c.id) != self.editing());
        let same = others.find(|other| splat::content::links::same_name(&other.name, name))?;
        Some(format!("You already have a “{}”.", same.name))
    }

    /// Which details differ from the saved ones: the name, the folder.
    fn edited(&self) -> Option<(bool, bool)> {
        let saved = self.campaign(self.editing()?)?;
        Some((
            self.fields.name.trim() != self.fields.given,
            Path::new(self.fields.path.trim()) != saved.path,
        ))
    }

    pub fn form_unchanged(&self) -> bool {
        self.edited() == Some((false, false))
    }

    pub fn form_reason_words(&self) -> Option<&'static str> {
        let path = self.fields.path.trim();
        let unnamed = self.fields.name.trim().is_empty();
        if !path.is_empty() && !Path::new(path).is_absolute() {
            return Some("Enter the full folder path or choose a folder.");
        }
        if self.editing().is_none() {
            match self.add_action() {
                _ if self.folder_unread() || matches!(self.folder, Folder::Checking(_)) => {
                    return None;
                }
                AddAction::Add if unnamed && path.is_empty() => {
                    return Some("Type a name to start a campaign, or browse to open one.");
                }
                AddAction::Add => {}
                _ => return None,
            }
        }
        if unnamed {
            Some("Enter a campaign name first.")
        } else {
            path.is_empty().then_some("Choose a folder first.")
        }
    }

    /// Read the folder again, and stop if it changed since the check.
    fn checked_folder(&mut self) -> Result<(PathBuf, Option<Campaign>), String> {
        let path = PathBuf::from(self.fields.path.trim())
            .canonicalize()
            .map_err(|_| "Choose an existing campaign folder.")?;
        let found = discover_folder(&path);
        if self.editing().is_none()
            && found.as_ref().ok().map(Option::as_ref) != Some(self.folder.campaign())
        {
            self.folder_checked(found);
            return Err(self.form_error.take().unwrap_or_else(|| {
                "This campaign changed. Check the folder and name again.".into()
            }));
        }
        Ok((path, found?))
    }

    /// Save the form. Answers the campaign as it was when the save also linked it.
    pub fn commit_form(&mut self) -> Option<Campaign> {
        self.form_error = None;
        self.save_form().unwrap_or_else(|error| {
            self.form_error = Some(error);
            None
        })
    }

    fn save_form(&mut self) -> Result<Option<Campaign>, String> {
        let editing = self.editing();
        if editing.is_none() && self.folder.campaign().is_none() {
            make_folder(self.fields.path.trim(), &self.data)?;
        }
        let (path, found) = self.checked_folder()?;
        let linking = found.clone().filter(|_| self.open_link().is_some());
        let name = self.fields.name.trim();
        let mut campaign = match (editing, found) {
            (Some(_), None) => {
                return Err("Choose the folder containing this campaign’s manifest.".into());
            }
            (Some(id), Some(c)) if id != c.id => {
                return Err("This folder belongs to another campaign.".into());
            }
            (_, Some(c)) => c,
            (None, None) => Campaign::local(Uuid::new_v4(), name, path),
        };
        if self.edited().is_some_and(|(renamed, _)| renamed) {
            if campaign.name != self.fields.given && campaign.name != name {
                let reload = design::RELOAD;
                return Err(format!(
                    "Campaign settings changed on disk. {reload}, then save."
                ));
            }
            campaign.name = name.into();
        }
        if self.linked_elsewhere(&campaign) {
            return Err(OTHER_LINK.into());
        }
        if let FormOwner::Import(id) = &self.owner {
            campaign.dndbeyond_campaign_id = Some(id.clone());
            campaign.dndbeyond_campaign_name = Some(self.fields.given.clone());
        }
        let mut data = self.data.clone();
        let id = campaign.id;
        if let Some(old) = data.campaigns.iter_mut().find(|c| c.id == id) {
            if old
                .path
                .canonicalize()
                .is_ok_and(|path| path != campaign.path)
            {
                if let Folder::Open(source) = &self.folder {
                    self.folder = Folder::Copy(source.clone());
                }
                return Err(format!(
                    "This campaign is already in Splat. Adding the copy in {} changes its heading, gives its notes new IDs, updates references and removes its D&D Beyond link. The original stays as it is.",
                    campaign.path.display()
                ));
            }
            *old = campaign;
        } else {
            data.campaigns.push(campaign);
        }
        if editing.is_none() {
            data.active_campaign_id = Some(id);
        }
        self.persist(data)?;
        self.close_form();
        if editing.is_none() {
            self.form_open = false;
            self.added = linking.is_none().then_some(id);
        }
        Ok(linking)
    }

    /// Give the checked folder a new identity, and open it as a campaign of its own.
    pub fn register_copy(&mut self) {
        self.form_error = self.write_campaign_copy().err();
    }

    fn write_campaign_copy(&mut self) -> Result<(), String> {
        let (path, _) = self.checked_folder()?;
        if !self.copy_offer() {
            return Err("Check the copied folder first.".into());
        }
        self.data
            .check_folders(Some((&path, FolderKind::Campaign)))?;
        self.check_settings(&self.data)?;
        let copy = PackageCopy::write_campaign(&path, &self.fields.name)?;
        let campaign = CampaignDocument::discover(&path)?.ok_or("Campaign.md is missing.")?;
        let id = campaign.id;
        let mut data = self.data.clone();
        let before = data.active_campaign_id.replace(id);
        data.campaigns.push(campaign);
        if let Err(error) = self.persist(data) {
            return Err(copy.roll_back(error));
        }
        self.close_form();
        self.form_open = false;
        self.added = Some(id);
        let name = self.campaign_label(id).unwrap_or_default();
        self.acts.done(
            id,
            format!(
                "Added “{name}” as a new campaign (a copy of a folder Splat knows). Its D&D Beyond link is off."
            ),
            "Undo add campaign",
            move |page| {
                let mut data = page.data.clone();
                data.campaigns.retain(|campaign| campaign.id != id);
                if data.active_campaign_id == Some(id) {
                    data.active_campaign_id = before.filter(|id| page.campaign(*id).is_some());
                }
                page.check_settings(&data)?;
                copy.undo()?;
                page.save_settings(data)
            },
        );
        Ok(())
    }

    pub fn remove_from_splat(&mut self, id: Uuid) {
        let mut data = self.data.clone();
        let Some(at) = data.campaigns.iter().position(|c| c.id == id) else {
            return;
        };
        let mut words = format!(
            "Removed “{}”. Folder kept.",
            self.campaign_label(id).unwrap_or_default()
        );
        let campaign = data.campaigns.remove(at);
        let next = data.campaigns.first().map(|c| c.id);
        let was_open = data.active_campaign_id == Some(id);
        if was_open {
            data.active_campaign_id = next;
        }
        if let Err(error) = self.persist(data) {
            self.error = Some(error);
            return;
        }
        if let Some(name) = next
            .filter(|_| was_open)
            .and_then(|id| self.campaign_label(id))
        {
            words += &format!(" Opened “{name}”.");
        }
        let label = format!("Undo remove {}", campaign.name);
        self.acts.done(id, words, label, move |page| {
            let mut data = page.data.clone();
            let in_splat = |c: &Campaign| c.id == id || c.path == campaign.path;
            if data.campaigns.iter().any(in_splat) {
                return Err(format!("{} is in Splat again.", campaign.name));
            }
            let restored = CampaignDocument::load(&campaign)
                .map_err(|error| format!("Undo cannot put {} back: {error}", campaign.name))?;
            let at = at.min(data.campaigns.len());
            data.campaigns.insert(at, restored.campaign);
            if was_open && data.active_campaign_id == next {
                data.active_campaign_id = Some(id);
            }
            page.save_settings(data)
        });
    }

    pub fn choose(&mut self, id: Option<Uuid>) {
        let mut data = self.data.clone();
        data.active_campaign_id = id;
        let Err(error) = self.persist(data) else {
            return;
        };
        let label = |id: Option<Uuid>| id.and_then(|id| self.campaign_label(id));
        let tried = label(id).map_or("Could not close the campaign.".into(), |name| {
            format!("Could not open “{name}”.")
        });
        let kept = label(self.active_id())
            .map_or(String::new(), |name| format!(" “{name}” is still open."));
        self.switch_error = Some(format!("{tried}{kept} {error}"));
    }

    fn check_settings(&self, data: &UserData) -> Result<(), String> {
        if !self.writable {
            return Err("Reload valid campaign settings before saving.".into());
        }
        let store = self.store.as_ref().ok_or("Settings are unavailable.")?;
        store.check_save(data)
    }

    pub fn reload_from_disk(&mut self) {
        let Some(store) = &mut self.store else {
            return;
        };
        self.form_error = None;
        self.folder = Folder::Unchecked;
        let loaded = store.load().and_then(|mut data| {
            self.read_manifests(&mut data);
            data.validate()?;
            Ok(data)
        });
        self.writable = loaded.is_ok();
        match loaded {
            Ok(data) => {
                if let Some(id) = self.editing()
                    && let Some(saved) = data.campaigns.iter().find(|c| c.id == id)
                {
                    self.start_edit(saved, false);
                }
                // The DM asked for the files: a typed name can take the place of theirs.
                for saved in &data.campaigns {
                    let owner = FormOwner::Details(saved.id);
                    let open = (self.owner == owner).then_some(&mut self.fields);
                    for fields in open.into_iter().chain(self.held.get_mut(&owner)) {
                        fields.given.clone_from(&saved.name);
                    }
                }
                self.replace_data(data);
                self.switch_error = None;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Read the name in each `Campaign.md` at the next poll: another app can have changed it.
    pub fn check_names(&mut self) {
        self.names_due = true;
    }

    /// Each campaign takes the name that its file gives. The link, the folder and a file with a
    /// fault wait for `reload_from_disk`.
    pub fn poll_names(&mut self, ctx: &crate::state_context::StateContext) {
        if std::mem::take(&mut self.names_due) {
            let files = self.held_manifests.get_mut();
            for campaign in &self.data.campaigns {
                let id = campaign.id;
                if let Some((file, _)) = files.get(&id)
                    && !self.manifest_errors.contains_key(&id)
                    && !self.names.contains_key(&id)
                {
                    let (campaign, file) = (campaign.clone(), file.clone());
                    let read = ctx.background(move || name_in(campaign, &file));
                    self.names.insert(id, read);
                }
            }
        }
        let mut found = Vec::new();
        self.names.retain(|_, read| {
            let answer = read.try_recv();
            let waits = answer == Err(mpsc::TryRecvError::Empty);
            found.extend(answer.ok().flatten());
            waits
        });
        for (then, name, words) in found {
            let mut data = self.data.clone();
            // A save since then has read the file itself.
            let Some(campaign) = data.campaigns.iter_mut().find(|now| **now == then) else {
                continue;
            };
            self.held_manifests.get_mut().insert(then.id, words);
            if campaign.name != name {
                campaign.name = name;
                self.replace_data(data);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reading_names(&self) -> bool {
        self.names_due || !self.names.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_names(&mut self) {
        let reads = self.names.values_mut();
        reads.for_each(crate::state_context::wait_for_answer);
    }

    fn read_manifests(&mut self, data: &mut UserData) {
        self.manifest_errors.clear();
        for campaign in &mut data.campaigns {
            match CampaignDocument::load(campaign) {
                Ok(document) => {
                    self.remember_campaign_document(&document);
                    *campaign = document.campaign;
                }
                Err(error) => {
                    let error = format!("{}: {error}", campaign.path.display());
                    self.manifest_errors.insert(campaign.id, error);
                    *campaign =
                        crate::persistence::registration(campaign.id, campaign.path.clone());
                }
            }
        }
    }

    pub fn remember_campaign_document(&self, document: &CampaignDocument) {
        self.held_manifests.borrow_mut().insert(
            document.campaign.id,
            (document.path.clone(), document.text.clone()),
        );
    }

    /// Write the settings, and each manifest whose campaign changed, as one save.
    fn persist(&mut self, data: UserData) -> Result<(), String> {
        self.check_settings(&data)?;
        let mut changes = Vec::new();
        for campaign in &data.campaigns {
            let previous = self.campaign(campaign.id);
            if previous != Some(campaign) {
                self.check_selection_draft(campaign.id)?;
                let change = CampaignDocument::metadata_change(campaign, previous)?;
                if change.before != change.after {
                    changes.push(change);
                }
            }
        }
        if self.data.same_settings(&data) {
            crate::file_batch::apply(&changes)?;
        } else if let Some(store) = &mut self.store {
            store.save_with(&data, changes)?;
        }
        self.saved(data);
        Ok(())
    }

    /// Write the settings alone: every manifest is as the DM wants it.
    fn save_settings(&mut self, data: UserData) -> Result<(), String> {
        self.check_settings(&data)?;
        if let Some(store) = &mut self.store {
            store.save_with(&data, Vec::new())?;
        }
        self.saved(data);
        Ok(())
    }

    fn saved(&mut self, data: UserData) {
        let mut read = data.clone();
        self.read_manifests(&mut read);
        self.replace_data(if read.validate().is_ok() { read } else { data });
        self.switch_error = None;
        self.error = None;
    }

    fn replace_data(&mut self, data: UserData) {
        if self.data.active_campaign_id != data.active_campaign_id {
            self.added = None;
            self.acts.clear();
            self.links.clear();
            self.forms.clear();
            self.packages.clear();
        }
        let old = std::mem::replace(&mut self.data, data);
        let ids = old.campaigns.iter().chain(&self.data.campaigns);
        for id in ids.map(|c| c.id).collect::<std::collections::HashSet<_>>() {
            let before = old.campaigns.iter().find(|c| c.id == id);
            let after = self.data.campaigns.iter().find(|c| c.id == id);
            if before != after {
                self.acts.changed(id);
                self.forms.changed(id);
            }
            let link = |c: Option<&Campaign>| c.map(|c| c.dndbeyond_campaign_id.clone());
            if link(before) != link(after) {
                self.links.changed(id);
            }
        }
        let Some(id) = self.editing() else { return };
        let Some(name) = self.campaign(id).map(|saved| saved.name.clone()) else {
            return self.show_form(FormOwner::Local);
        };
        // A name that the DM did not change follows the file.
        if self.fields.name.trim() == self.fields.given {
            self.fields.name.clone_from(&name);
            self.fields.given = name;
        }
    }

    fn check_manifest_target(&self, campaign: &Campaign) -> Result<(), String> {
        if self.active_campaign().as_ref() != Some(campaign) {
            return Err("The campaign changed. Check the folder again.".into());
        }
        self.check_settings(&self.data)
    }

    pub fn holds_manifest(&self, id: Uuid) -> bool {
        self.held_manifests.borrow().contains_key(&id)
    }

    /// Write a missing Campaign.md: the words Splat last read, or a new one.
    pub fn write_campaign_again(&mut self, campaign: &Campaign) -> Result<ManifestWrite, String> {
        self.check_manifest_target(campaign)?;
        if CampaignDocument::discover(&campaign.path)?.is_some() {
            let reload = crate::design::RELOAD;
            return Err(format!("The campaign already has a Campaign.md. {reload}."));
        }
        let held = self.held_manifests.get_mut().get(&campaign.id).cloned();
        let (path, text) = match held {
            Some(held) => held,
            None => {
                let document = CampaignDocument::new(campaign)?;
                (document.path, document.text)
            }
        };
        let entry = splat::content::Entry::parse(&path, &text)?;
        let restored = crate::content_workspace::campaign_metadata(&entry, &campaign.path)?;
        if restored.id != campaign.id {
            return Err("The saved manifest belongs to another campaign.".into());
        }
        if let Some(id) = &restored.dndbeyond_campaign_id
            && self
                .linked_campaign(id)
                .is_some_and(|other| other.id != campaign.id)
        {
            return Err(OTHER_LINK.into());
        }
        let write = ManifestWrite::restore_campaign(campaign, &path, &text)?;
        self.reload_from_disk();
        Ok(write)
    }

    pub fn undo_campaign_write(
        &mut self,
        campaign: &Campaign,
        write: &ManifestWrite,
    ) -> Result<(), String> {
        self.check_manifest_target(campaign)?;
        write.undo()?;
        self.reload_from_disk();
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn open_for_test(&mut self, campaign: &Campaign) {
        let mut data = self.data.clone();
        if self.campaign(campaign.id).is_none() {
            data.campaigns.push(campaign.clone());
        }
        data.active_campaign_id = Some(campaign.id);
        self.persist(data).unwrap();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn link(&mut self, remote: Option<String>) -> Result<(), String> {
        let id = self.active_id().ok_or("Select a local campaign.")?;
        self.write_link(id, remote, None)
    }

    pub(crate) fn write_link(
        &mut self,
        id: Uuid,
        remote: Option<String>,
        name: Option<String>,
    ) -> Result<(), String> {
        let mut data = self.data.clone();
        let c = data
            .campaigns
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or("That campaign is no longer in Splat.")?;
        c.dndbeyond_campaign_id = remote;
        c.dndbeyond_campaign_name = name;
        self.persist(data)
    }

    pub(crate) fn cache_remote_name(
        &mut self,
        id: Uuid,
        remote: &str,
        name: &str,
    ) -> Result<(), String> {
        if self.check_selection_draft(id).is_ok()
            && self
                .linked_campaign(remote)
                .is_some_and(|c| c.id == id && c.dndbeyond_campaign_name.as_deref() != Some(name))
        {
            self.write_link(id, Some(remote.into()), Some(name.into()))?;
        }
        Ok(())
    }

    pub fn linked_campaign(&self, remote_id: &str) -> Option<&Campaign> {
        self.all().iter().find(|c| links_to(c, remote_id))
    }

    pub fn modules(&self) -> &[Module] {
        &self.data.modules
    }

    pub fn registered_module(&self, id: Uuid) -> Option<&Module> {
        self.modules().iter().find(|module| module.id == id)
    }

    pub fn unregistered_modules(&self) -> &[Module] {
        &self.data.unregistered_modules
    }

    pub fn unregistered_module(&self, id: Uuid) -> Option<&Module> {
        let mut known = self.unregistered_modules().iter();
        known.find(|module| module.id == id)
    }

    pub fn package_folder(&self, name: &str) -> Result<PathBuf, String> {
        let store = self
            .store
            .as_ref()
            .ok_or("The settings folder is not available.")?;
        Ok(store
            .path
            .parent()
            .ok_or("The settings folder is not available.")?
            .join("packages")
            .join(name))
    }

    pub fn selection_block(&self) -> Option<&'static str> {
        let draft = self
            .selection_draft
            .filter(|id| Some(*id) == self.active_id());
        draft.map(|_| SELECTION_DRAFT)
    }

    pub fn check_choice(&self) -> Result<(), String> {
        self.selection_block().map_or(Ok(()), |why| Err(why.into()))
    }

    /// Unsaved package choices hold the manifest of their campaign.
    fn check_selection_draft(&self, campaign: Uuid) -> Result<(), String> {
        if self.selection_draft == Some(campaign) {
            return Err(SELECTION_DRAFT.into());
        }
        Ok(())
    }

    pub fn register_module(&mut self, module: Module) -> Result<(), String> {
        if let Some(registered) = self
            .data
            .modules
            .iter()
            .find(|m| m.id == module.id || m.path == module.path)
        {
            return Err(format!(
                "This folder has the same package identity as {} ({}). Choose a package with a different identity.",
                registered.name, registered.id
            ));
        }
        self.check_package(&module.path, Self::module_namespace(&module).as_deref())?;
        self.restore_module(module, None)
    }

    fn module_namespace(module: &Module) -> Option<String> {
        splat::content::read_directory(&module.path)
            .ok()?
            .0
            .into_iter()
            .find(|entry| entry.kind == "package")?
            .fields
            .get("splat_namespace")?
            .as_str()
            .map(str::to_owned)
    }

    pub(crate) fn check_package(&self, path: &Path, namespace: Option<&str>) -> Result<(), String> {
        self.data.check_folders(Some((path, FolderKind::Package)))?;
        if let Some(namespace) = namespace
            && self
                .data
                .modules
                .iter()
                .any(|known| namespace == Self::module_namespace(known).unwrap_or_default())
        {
            return Err(format!(
                "The namespace {namespace} is already registered. Use a different namespace."
            ));
        }
        self.check_settings(&self.data)
    }

    pub fn restore_module(
        &mut self,
        module: Module,
        expected: Option<&Module>,
    ) -> Result<(), String> {
        if self.registered_module(module.id) != expected {
            return Err("The package registration changed. Check its folder again.".into());
        }
        let mut data = self.data.clone();
        data.unregistered_modules
            .retain(|known| known.id != module.id);
        data.modules.retain(|known| known.id != module.id);
        data.modules.push(module);
        self.persist(data)
    }

    pub fn rename_module(&mut self, id: Uuid, name: String) -> Result<(), String> {
        let mut data = self.data.clone();
        let module = data
            .modules
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or("Package is no longer registered.")?;
        module.name = name;
        self.persist(data)
    }

    pub fn unregister_module(&mut self, module: &Module) -> Result<(), String> {
        let id = module.id;
        if self.registered_module(id) != Some(module) {
            return Err("The package registration changed. Check its folder again.".into());
        }
        for campaign in &self.data.campaigns {
            let Ok(mut document) = CampaignDocument::load(campaign) else {
                continue;
            };
            let mut changed = false;
            for selection in &mut document.selections {
                if selection.package.id == Some(id) && selection.name.as_ref() != Some(&module.name)
                {
                    selection.name = Some(module.name.clone());
                    changed = true;
                }
            }
            if changed {
                self.check_selection_draft(campaign.id)?;
                document.save()?;
            }
        }
        let mut data = self.data.clone();
        data.unregistered_modules.retain(|known| known.id != id);
        data.unregistered_modules.push(module.clone());
        data.modules.retain(|m| m.id != id);
        self.persist(data)
    }
}

const SELECTION_DRAFT: &str = "Save or discard your changes in Campaign → Packages first.";
const OTHER_LINK: &str = "This folder is linked to another D&D Beyond campaign.";
pub const FOLDER_HELP: &str = "Splat keeps the campaign here as Markdown notes. You can also edit them in another editor. An Obsidian vault works.";

fn links_to(campaign: &Campaign, remote_id: &str) -> bool {
    let Ok(remote) = remote_id.parse::<u64>() else {
        return false;
    };
    campaign
        .dndbeyond_campaign_id
        .as_deref()
        .and_then(|id| id.parse::<u64>().ok())
        == Some(remote)
}

fn name_in(campaign: Campaign, file: &str) -> Option<NameRead> {
    let text = std::fs::read_to_string(campaign.path.join(file)).ok()?;
    let entry = splat::content::Entry::parse(file, &text).ok()?;
    let own = entry.kind == "campaign" && entry.id == campaign.id;
    own.then(|| (campaign, entry.name.clone(), (file.to_owned(), text)))
}

fn discover_folder(path: &Path) -> Result<Option<Campaign>, String> {
    let root = path
        .canonicalize()
        .map_err(splat_content::file_fault::on_read(path))?;
    if root.parent().is_none() || !root.is_dir() {
        return Err("Choose a campaign folder inside a drive.".into());
    }
    CampaignDocument::discover(&root)
}

fn make_folder(path: &str, data: &UserData) -> Result<(), String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("Enter the full folder path or choose a folder.".into());
    }
    if path.exists() {
        return Ok(());
    }
    data.check_folders(Some((path, FolderKind::Campaign)))?;
    std::fs::create_dir_all(path).map_err(splat_content::file_fault::on_make_folder(path))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    impl Campaigns {
        fn add_folder(&mut self, name: &str, path: &Path) {
            self.fields.name = name.into();
            self.fields.path = path.to_string_lossy().into_owned();
            self.save_form().unwrap();
        }
    }
    #[test]
    fn broken_campaign_manifest_does_not_hide_other_campaigns() {
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("settings.json");
        let mut campaigns = Campaigns::at(settings.clone());
        for name in ["Broken", "Healthy"] {
            let folder = temp.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            campaigns.add_folder(name, &folder);
        }
        let healthy = campaigns.active_campaign().unwrap();
        let path = temp.path().join("Broken/Campaign.md");
        let valid = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, "---\nsplat_id: [\n---\n").unwrap();
        campaigns.reload_from_disk();
        assert_eq!(campaigns.all().len(), 2);
        assert_eq!(campaigns.active_campaign(), Some(healthy.clone()));
        let broken = campaigns.all()[0].id;
        assert!(
            campaigns
                .manifest_error(broken)
                .unwrap()
                .contains("Campaign.md")
        );
        std::fs::write(&path, &valid).unwrap();
        std::fs::write(path.with_file_name("Campaign copy.md"), &valid).unwrap();
        let reopened = Campaigns::at(settings);
        assert_eq!(reopened.active_campaign(), Some(healthy));
        assert!(
            reopened
                .manifest_error(broken)
                .unwrap()
                .contains("Campaign copy.md")
        );
    }
    #[test]
    fn deleted_campaign_manifest_needs_explicit_repair_and_keeps_held_choices() {
        let temp = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.add_folder("Home", temp.path());
        campaigns.link(Some("12".into())).unwrap();
        let campaign = campaigns.active_campaign().unwrap();
        let path = campaign.path.join("Campaign.md");
        let text = std::fs::read_to_string(&path).unwrap().replace(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_session_folder: My sessions\ntags: [keep]",
        );
        std::fs::write(&path, &text).unwrap();
        campaigns.reload_from_disk();
        let text = format!("{text}\nLatest words read by the Campaign page.\n");
        std::fs::write(&path, &text).unwrap();
        campaigns.remember_campaign_document(&CampaignDocument::load(&campaign).unwrap());
        std::fs::remove_file(&path).unwrap();
        campaigns.reload_from_disk();
        assert!(!path.exists());
        assert!(CampaignDocument::load(&campaign).is_err());
        assert!(
            campaigns
                .manifest_error(campaign.id)
                .unwrap()
                .contains("Campaign.md is missing")
        );
        assert!(campaigns.holds_manifest(campaign.id));
        let missing = campaigns.active_campaign().unwrap();
        assert_eq!(missing.dndbeyond_campaign_id, None);
        assert!(campaigns.write_campaign_again(&campaign).is_err());
        let write = campaigns.write_campaign_again(&missing).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert_eq!(campaigns.active_campaign().as_ref(), Some(&campaign));
        assert!(campaigns.manifest_error(campaign.id).is_none());
        campaigns.undo_campaign_write(&campaign, &write).unwrap();
        assert!(!path.exists());
        assert_eq!(campaigns.active_campaign().as_ref(), Some(&missing));
        assert!(campaigns.manifest_error(campaign.id).is_some());
        let write = campaigns.write_campaign_again(&missing).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        let outside = format!("{text}\nOutside notes.\n");
        std::fs::write(&path, &outside).unwrap();
        assert!(campaigns.undo_campaign_write(&campaign, &write).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), outside);
    }
    #[test]
    fn resume_both_campaign_details_in_the_same_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut campaigns = Campaigns::at(path.clone());
        for name in ["North", "South"] {
            campaigns.set_form_name(name);
            campaigns.set_form_path(&dir.path().join(name).to_string_lossy());
            campaigns.save_form().unwrap();
        }
        let owners = campaigns.all().to_vec();
        for campaign in &owners {
            campaigns.start_edit(campaign, false);
            campaigns.set_form_name(&format!("{} draft", campaign.name));
        }
        campaigns.focus_add();
        assert!(campaigns.details_pending());
        for campaign in &owners {
            assert_eq!(campaigns.details_action(campaign.id), "Resume details");
            campaigns.start_edit(campaign, false);
            assert_eq!(campaigns.fields.name, format!("{} draft", campaign.name));
            campaigns.set_form_path(&dir.path().to_string_lossy());
            campaigns.commit_form();
            assert!(campaigns.error().is_some());
            campaigns.cancel_form();
            assert!(campaigns.error().is_none());
        }
        campaigns.set_form_name("Local draft");
        campaigns.cancel_form();
        let clear = campaigns.forms.of("local").unwrap().id;
        campaigns.start_edit(&owners[1], false);
        campaigns.set_form_name("South draft");
        crate::design::acts::undo(&mut campaigns, |c| &mut c.forms, clear);
        assert_eq!(
            campaigns.form_words().0,
            "South draft",
            "the open form keeps its words"
        );
        campaigns.cancel_form();
        // Another program renames North under its open form, and a save of South reads that name.
        campaigns.start_edit(&owners[0], false);
        campaigns.set_form_name("My draft");
        let manifest = owners[0].path.join("Campaign.md");
        let words = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, words.replace("North", "Outside")).unwrap();
        campaigns.link(Some("123".into())).unwrap();
        campaigns.focus_add();
        campaigns.start_edit(&campaigns.all()[0].clone(), false);
        let name = |campaigns: &Campaigns| {
            let read = CampaignDocument::load(&campaigns.all()[0]).unwrap();
            read.campaign.name
        };
        assert!(campaigns.save_form().is_err());
        assert_eq!(name(&campaigns), "Outside");
        campaigns.reload_from_disk();
        campaigns.save_form().unwrap();
        assert_eq!(name(&campaigns), "My draft");
        // The same reload counts for a form that is not on screen.
        campaigns.start_edit(&campaigns.all()[0].clone(), false);
        campaigns.set_form_name("Held draft");
        campaigns.start_edit(&campaigns.all()[1].clone(), false);
        let words = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, words.replace("My draft", "Outside")).unwrap();
        campaigns.reload_from_disk();
        campaigns.start_edit(&campaigns.all()[0].clone(), false);
        campaigns.save_form().unwrap();
        assert_eq!(name(&campaigns), "Held draft");
    }
    /// The window comes back after another program wrote the file of North.
    #[test]
    fn a_campaign_takes_the_name_in_its_file_when_the_window_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        for name in ["North", "South"] {
            campaigns.set_form_name(name);
            campaigns.set_form_path(&dir.path().join(name).to_string_lossy());
            campaigns.save_form().unwrap();
        }
        let ctx = crate::state_context::StateContext::new();
        let back = |campaigns: &mut Campaigns| {
            campaigns.check_names();
            campaigns.poll_names(&ctx);
            campaigns.wait_for_names();
            campaigns.poll_names(&ctx);
            assert!(!campaigns.reading_names());
            let names = campaigns.all().iter().map(|campaign| &*campaign.name);
            names.collect::<Vec<_>>().join(", ")
        };
        let ids = [0, 1].map(|at: usize| campaigns.all()[at].id);
        campaigns.choose(Some(ids[0]));
        let folders = ["North", "South"].map(|name| dir.path().join(name));
        let [file, other] = folders.each_ref().map(|at| at.join("Campaign.md"));
        let words = std::fs::read_to_string(&file).unwrap();
        let named = |name: &str| {
            let words = words.replace("splat_name: North", &format!("splat_name: {name}"));
            words.replace("splat_schema: 2", "splat_schema: 2\ntags: [keep]")
        };
        let kept = |campaigns: &Campaigns| ids.map(|id| campaigns.acts.of(id).is_some());
        let broken = "---\nsplat_id: [\n---\n".to_owned();
        let of_south = std::fs::read_to_string(&other).unwrap();
        let linked = named("Linked").replace("campaign_id: null", "campaign_id: '12'");
        for (change, text, list, undo) in [
            ("other words", named("North"), "North, South", [true; 2]),
            ("a name", named("Outside"), "Outside, South", [false, true]),
            ("a fault", broken, "Outside, South", [true; 2]),
            ("no name", named("''"), "Outside, South", [true; 2]),
            ("another id", of_south, "Outside, South", [true; 2]),
            ("name and link", linked, "Linked, South", [false, true]),
        ] {
            for id in ids {
                let undo = |_: &mut Campaigns| Ok(());
                campaigns.acts.done(id, "Done.", "Undo", undo);
            }
            std::fs::write(&file, text).unwrap();
            assert_eq!(back(&mut campaigns), list, "{change}");
            assert_eq!(kept(&campaigns), undo, "{change}");
        }
        let discovered = CampaignDocument::discover(&folders[0]).unwrap().unwrap();
        assert_eq!(discovered.dndbeyond_campaign_id.as_deref(), Some("12"));
        assert_eq!(campaigns.all()[0].dndbeyond_campaign_id, None);
        let link = Some("34".into());
        let refused = campaigns.write_link(ids[0], link, None).unwrap_err();
        assert!(refused.contains("changed on disk"), "{refused}");

        // The form follows the file until the DM types a name.
        let away = dir.path().join("away");
        std::fs::rename(&folders[0], &away).unwrap();
        assert_eq!(back(&mut campaigns), "Linked, South", "no folder");
        std::fs::rename(&away, &folders[0]).unwrap();
        std::fs::write(&file, named("Third")).unwrap();
        campaigns.start_edit(&campaigns.all()[0].clone(), false);
        assert_eq!(back(&mut campaigns), "Third, South");
        assert_eq!(campaigns.form_words().0, "Third");
        assert!(campaigns.form_unchanged());
        campaigns.set_form_name("Mine");
        std::fs::write(&file, named("Fourth")).unwrap();
        assert_eq!(back(&mut campaigns), "Fourth, South");
        assert_eq!(campaigns.form_words().0, "Mine");
        assert!(campaigns.save_form().is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), named("Fourth"));
        // The copy that a repair writes has the last words, also those that came after the name.
        let more = named("Fourth") + "\nA storm comes.\n";
        std::fs::write(&file, &more).unwrap();
        assert_eq!(back(&mut campaigns), "Fourth, South");
        std::fs::remove_file(&file).unwrap();
        let north = campaigns.all()[0].clone();
        campaigns.write_campaign_again(&north).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), more);

        // A save during the read has the last word: the answer for North comes after it.
        std::fs::write(&file, named("Fifth")).unwrap();
        let late = name_in(north, "Campaign.md").expect("the name before the save");
        let (send, answer) = mpsc::channel();
        campaigns.names.insert(ids[0], answer);
        campaigns.reload_from_disk();
        campaigns.save_form().unwrap();
        send.send(Some(late)).unwrap();
        campaigns.poll_names(&ctx);
        assert_eq!(campaigns.all()[0].name, "Mine");
        let saved = std::fs::read_to_string(&file).unwrap();
        assert_eq!(campaigns.held_manifests.get_mut()[&ids[0]].1, saved);
        // A fault waits for the reload.
        std::fs::remove_file(&file).unwrap();
        campaigns.reload_from_disk();
        std::fs::write(&file, named("Sixth")).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(campaigns.manifest_error(ids[0]).is_some());
    }
    #[test]
    fn unregistering_keeps_package_names_and_finding_a_folder_restores_one_registration() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("campaign");
        std::fs::create_dir(&folder).unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        // An act that waits for its folder never acts for the form that the DM opens next.
        campaigns.set_form_path(&folder.to_string_lossy());
        let ctx = crate::state_context::StateContext::new();
        assert!(campaigns.ask_when_read(AddAction::Add, &ctx));
        campaigns.begin_import("12", "First name");
        assert!(campaigns.fields.suggested && !campaigns.poll_folder());
        campaigns.set_form_path("/typed/folder");
        campaigns.focus_add();
        campaigns.begin_import("12", "Campaign");
        assert_eq!(campaigns.form_words(), ("Campaign", "/typed/folder"));
        campaigns.set_form_name("Typed name");
        campaigns.focus_add();
        campaigns.begin_import("12", "Third name");
        assert_eq!(campaigns.form_words(), ("Typed name", "/typed/folder"));
        campaigns.fields.path = folder.to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
        let campaign = campaigns.active_campaign().unwrap();
        let package = Module {
            id: Uuid::new_v4(),
            name: "Ashen Marches".into(),
            path: temp.path().join("old-folder"),
        };
        campaigns.register_module(package.clone()).unwrap();
        let mut document = CampaignDocument::load(&campaign).unwrap();
        document
            .selections
            .push(crate::content_workspace::PackageSelection::all(
                None, package.id,
            ));
        document.save().unwrap();
        campaigns.unregister_module(&package).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(
            document
                .selections
                .iter()
                .find(|selection| selection.package.id == Some(package.id))
                .unwrap()
                .name
                .as_deref(),
            Some("Ashen Marches")
        );
        assert!(campaigns.modules().is_empty());
        let reopened = Campaigns::at(temp.path().join("settings.json"));
        assert_eq!(reopened.unregistered_module(package.id), Some(&package));
        campaigns.restore_module(package.clone(), None).unwrap();
        assert!(campaigns.unregistered_module(package.id).is_none());
        let mut moved = package.clone();
        moved.path = temp.path().join("new-folder");
        campaigns
            .restore_module(moved.clone(), Some(&package))
            .unwrap();
        assert_eq!(campaigns.modules(), std::slice::from_ref(&moved));
        assert!(campaigns.restore_module(package.clone(), None).is_err());
        assert!(campaigns.unregister_module(&package).is_err());
        let mut overlapping = package;
        overlapping.path = folder;
        assert!(campaigns.restore_module(overlapping, Some(&moved)).is_err());
        assert_eq!(campaigns.modules()[0].path, temp.path().join("new-folder"));
    }
}
