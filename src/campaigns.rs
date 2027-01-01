use crate::{
    content_workspace::{CampaignDocument, CampaignReadError, ManifestWrite, PackageCopy},
    design, file_act,
    file_batch::Change,
    persistence::{Campaign, FolderKind, Module, Store, UserData, old_names_after},
};
use splat::content::{CampaignReader, SeenCampaigns};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};
use uuid::Uuid;

#[derive(Default)]
struct Fields {
    name: String,
    path: String,
    /// The name that D&D Beyond gave. Another name in the field is the DM's.
    given: String,
    suggested: bool,
    /// Splat gave the name of the folder. Another folder gives another name.
    named_by_folder: bool,
}

impl Fields {
    fn edited(&self) -> bool {
        self.name != self.given || !self.suggested && !self.path.is_empty()
    }
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
enum FormOwner {
    #[default]
    Local,
    Import(String),
}

impl FormOwner {
    fn key(&self) -> String {
        match self {
            Self::Local => "local".into(),
            Self::Import(id) => format!("import-{id}"),
        }
    }
}

type FolderRead = (SeenCampaigns, Result<Option<Campaign>, String>);

#[derive(Default)]
enum Folder {
    #[default]
    Unchecked,
    Checking(mpsc::Receiver<FolderRead>),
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

/// The campaign before the read and after it, and its file with the words.
type NameRead = (Campaign, Campaign, (String, String));

/// A name and file, a failed folder read, or no change.
type NameAnswer = Result<NameRead, Option<Box<(Campaign, Fault)>>>;

/// A synchronous save or Packages can answer a check before its worker replies.
struct NameCheck {
    answer: mpsc::Receiver<NameAnswer>,
    take: NameUse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameUse {
    Name,
    Whole,
    Answered,
}

impl From<mpsc::Receiver<NameAnswer>> for NameCheck {
    fn from(answer: mpsc::Receiver<NameAnswer>) -> Self {
        Self {
            answer,
            take: NameUse::Name,
        }
    }
}

#[derive(Default, Debug, PartialEq)]
enum FileIssue {
    #[default]
    Other,
    Missing {
        occupied: Option<String>,
    },
    Check(String),
}

/// A failed file check does not discard a good registration or the last readable copy.
#[derive(Default, Debug)]
struct Fault {
    why: String,
    file: FileIssue,
    /// The files of the folder at the last read that failed.
    seen: Option<u64>,
}

/// A registration that still needs the whole campaign on its next good read.
enum Pending {
    Unread,
    Link { campaign: Campaign, why: String },
}

impl Fault {
    fn new(campaign: &Campaign, error: &CampaignReadError) -> Self {
        let file = if error.can_choose_folder() {
            let occupied =
                matches!(error, CampaignReadError::Occupied).then(|| "Campaign.md".into());
            FileIssue::Missing { occupied }
        } else if let Some(repair) = error.repair() {
            FileIssue::Check(repair.path.clone())
        } else {
            FileIssue::Other
        };
        Self {
            why: format!("{}: {}", campaign.path.display(), error.message()),
            file,
            seen: None,
        }
    }
}

/// What the missing-file action actually put back.
pub enum CampaignWrite {
    Restored(ManifestWrite),
    Created(ManifestWrite),
}

#[derive(Default)]
pub struct Campaigns {
    store: Option<Store>,
    data: UserData,
    /// Keep the selected campaign's reader here, out of Undo and saved settings.
    reader: Option<CampaignReader>,
    /// A package stays available until the settings list replaces or removes it.
    package_readers: Vec<CampaignReader>,
    /// The settings file was read, so a save keeps what it holds.
    pub writable: bool,
    error: Option<String>,
    form_error: Option<String>,
    pub switch_error: Option<String>,
    /// The campaign, the folder Splat did not take and why. Ends on its next good read.
    pub refused_folder: Option<(Uuid, PathBuf, String)>,
    manifest_errors: HashMap<Uuid, Fault>,
    pending: HashMap<Uuid, Pending>,
    /// The path and words of each manifest as Splat last read them.
    held_manifests: std::cell::RefCell<HashMap<Uuid, (String, String)>>,
    names_due: bool,
    /// The files that are read for their names. A slow drive holds only its own campaign.
    names: HashMap<Uuid, NameCheck>,
    owner: FormOwner,
    fields: Fields,
    /// The unfinished forms that are not on screen.
    held: HashMap<FormOwner, Fields>,
    /// Campaign files found by any Add form in this window.
    seen: SeenCampaigns,
    folder: Folder,
    /// The DM asked for this act before Splat knew the folder. Another answer needs another press.
    asked: Option<AddAction>,
    pub focus_name: bool,
    pub form_open: bool,
    pub acts: design::Acts<Self>,
    pub forms: design::Acts<Self>,
    pub links: design::Acts<Self>,
    /// A refused save belongs to the open campaign, even on the same account.
    pub link_error: Option<String>,
    pub packages: design::Acts<Self>,
    pub package_refresh: Option<PathBuf>,
    /// The DM asked for the open campaign, and not for a page of it. The next frame takes this.
    pub opened: bool,
}

pub fn folder_labels<'a>(
    folders: impl Iterator<Item = (&'a str, &'a Path)> + Clone + 'a,
) -> impl Iterator<Item = String> + 'a {
    folders
        .clone()
        .zip(folder_suffixes(folders, false))
        .map(|((name, _), suffix)| {
            if suffix.as_os_str().is_empty() {
                name.to_owned()
            } else {
                format!("{name} · {}", suffix.display())
            }
        })
}

fn folder_suffixes<'a>(
    folders: impl Iterator<Item = (&'a str, &'a Path)> + Clone + 'a,
    always: bool,
) -> impl Iterator<Item = &'a Path> + 'a {
    let candidates = folders.clone().map(move |(name, path)| {
        path.ancestors()
            .skip(usize::from(always))
            .map(move |prefix| (name, path.strip_prefix(prefix).unwrap()))
    });
    let mut counts = HashMap::new();
    for key in candidates.clone().flatten() {
        *counts.entry(key).or_insert(0) += 1;
    }
    candidates.map(move |mut choices| {
        choices
            .find(|key| counts[key] == 1)
            .map_or(Path::new(""), |(_, suffix)| suffix)
    })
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

    /// A copy can get a namesake later. Keep the folder on its result from the start.
    pub fn package_place(&self, package: &Module) -> String {
        let modules = self.modules().iter();
        let paths = modules.clone().map(|m| ("", m.path.as_path()));
        let suffix = modules
            .zip(folder_suffixes(paths, true))
            .find(|(m, _)| m.id == package.id)
            .map_or(package.path.as_path(), |(_, path)| path);
        format!("{}/", suffix.display())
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
        self.manifest_errors
            .get(&id)
            // For an open campaign the status and folder action already explain a missing file.
            .filter(|_| self.pending.contains_key(&id) || !self.confirmed_missing(id))
            .map(|fault| &*fault.why)
            .or_else(|| match self.pending.get(&id)? {
                Pending::Link { why, .. } => Some(why.as_str()),
                Pending::Unread => None,
            })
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

    /// Hold the words of the open form, and show the form of `owner` with the words it had.
    fn show_form(&mut self, owner: FormOwner) {
        let fields = std::mem::take(&mut self.fields);
        let old = std::mem::replace(&mut self.owner, owner);
        if fields.edited() {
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
        self.refresh_import(name);
    }

    /// A fresh list can rename the destination while the DM checks a folder.
    /// Keep the local fields and the result of the folder check.
    pub(crate) fn refresh_import(&mut self, name: &str) {
        if self.fields.given != name {
            // Only a new campaign uses the suggested name. An existing one
            // shows its saved name and keeps the new campaign fields aside.
            if self.folder.campaign().is_none() && self.fields.name == self.fields.given {
                self.fields.name = name.to_owned();
                if self.fields.path.is_empty() || self.fields.suggested {
                    self.suggest_folder();
                }
            }
            self.fields.given = name.to_owned();
            self.asked = None;
        }
    }

    pub fn focus_add(&mut self) {
        if self.owner != FormOwner::Local {
            self.show_form(FormOwner::Local);
        }
        self.form_open = true;
        self.focus_name = true;
    }

    /// Leave an import with its edits held for the next visit.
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

    /// The name in the form of a new campaign that the DM left with words in it.
    pub fn held_form(&self) -> Option<&str> {
        let (name, path) = self.form_words();
        let held = self.owner == FormOwner::Local && !(name.is_empty() && path.is_empty());
        (held && !self.form_open).then_some(name)
    }

    /// The local name waiting on this account row. An empty name can still have a folder.
    pub fn held_import(&self, id: &str) -> Option<&str> {
        let fields = self.held.get(&FormOwner::Import(id.to_owned()))?;
        Some(&fields.name)
    }

    fn close_form(&mut self) {
        self.fields = Fields::default();
        self.show_form(FormOwner::Local);
    }

    pub fn form_edited(&self) -> bool {
        self.fields.edited()
    }

    pub fn cancel_form(&mut self) {
        if self.form_edited() {
            let owner = self.owner.clone();
            let mut fields = std::mem::take(&mut self.fields);
            let (words, label) = match &owner {
                FormOwner::Local => (
                    "Cleared the campaign name and folder.".to_owned(),
                    "Undo clear",
                ),
                FormOwner::Import(_) => (
                    format!("Cleared the import of “{}”.", fields.given),
                    "Undo clear import",
                ),
            };
            self.forms.done(owner.key(), words, label, move |page| {
                match &owner {
                    FormOwner::Local => {
                        if page.owner != owner || !page.form_untouched() {
                            return Err("Open an empty new campaign form first.".into());
                        }
                        page.form_open = true;
                    }
                    FormOwner::Import(id) => {
                        if page.linked_campaign(id).is_some() {
                            return Err("This campaign is already linked.".into());
                        }
                        if page.held.contains_key(&owner)
                            || page.owner == owner && page.form_edited()
                        {
                            return Err("This import has other edits.".into());
                        }
                    }
                }
                page.show_form(owner.clone());
                page.fields = std::mem::take(&mut fields);
                page.focus_name = true;
                Ok(())
            });
        }
        self.close_form();
    }

    pub fn named_by_folder(&self) -> bool {
        self.fields.named_by_folder
    }

    /// The first campaign asks for a folder when there is a name to put in it.
    pub fn form_untouched(&self) -> bool {
        self.fields.name.is_empty()
            && self.fields.path.is_empty()
            && self.fields.given.is_empty()
            && !self.fields.suggested
            && !self.fields.named_by_folder
    }

    pub fn form_words(&self) -> (&str, &str) {
        (&self.fields.name, &self.fields.path)
    }

    fn edit_form(&mut self) {
        self.asked = None;
        self.forms.changed(self.owner.key());
    }

    pub fn set_form_name(&mut self, words: &str) {
        self.edit_form();
        if !self.copy_offer() {
            self.form_error = None;
        }
        self.fields.name = words.to_owned();
        self.fields.named_by_folder = false;
        if self.owner == FormOwner::Local && (self.fields.path.is_empty() || self.fields.suggested)
        {
            self.suggest_folder();
        }
    }

    pub fn set_form_path(&mut self, words: &str) {
        if self.fields.path == words {
            return;
        }
        self.edit_form();
        self.form_error = None;
        self.fields.path = words.to_owned();
        self.fields.suggested = false;
        if std::mem::take(&mut self.fields.named_by_folder) {
            self.fields.name.clear();
        }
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
        matches!(self.folder, Folder::Unchecked)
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
            let mut seen = SeenCampaigns::default();
            let found = if matches!(path.try_exists(), Ok(false)) {
                Ok(None)
            } else {
                inspect(&path, None, &mut seen)
            };
            (seen, found)
        }));
    }

    fn inspected(&mut self, (seen, found): FolderRead) {
        self.seen.extend(seen);
        self.folder_checked(found);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn checking_folder(&self) -> bool {
        matches!(self.folder, Folder::Checking(_))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_folder(&mut self) {
        if let Folder::Checking(job) = &self.folder {
            let result = job.recv().unwrap();
            self.inspected(result);
        }
    }

    /// True: the folder is read, and the act that waited for it can go on.
    pub fn poll_folder(&mut self) -> bool {
        if let Folder::Checking(job) = &self.folder {
            match job.try_recv() {
                Ok(result) => self.inspected(result),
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
            Ok(None) => {
                self.folder = Folder::New;
                self.name_from_folder();
            }
            Err(error) => self.form_error = Some(error),
        }
    }

    /// A folder without a campaign, such as an Obsidian vault, gives its own name to a form that
    /// has none.
    fn name_from_folder(&mut self) {
        let name = Path::new(self.fields.path.trim()).file_name();
        if let Some(name) = name.filter(|_| self.fields.name.trim().is_empty()) {
            self.fields.name = name.to_string_lossy().into_owned();
            self.fields.named_by_folder = true;
            // The DM sees the name before a second Enter makes the campaign.
            self.focus_name |= self.asked.take().is_some();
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
                true => "Splat will use this folder and add Campaign.md.".into(),
                false => "Splat will make this folder.".into(),
            },
        })
    }

    /// Another campaign has the name that the form gives.
    pub fn name_in_use(&self) -> Option<String> {
        match self.existing_name() {
            Some(_) => None,
            None => self.same_name(&self.fields.name, None),
        }
    }

    /// Another campaign than `named` has this name.
    pub fn same_name(&self, name: &str, named: Option<Uuid>) -> Option<String> {
        let mut others = self.all().iter().filter(|c| Some(c.id) != named);
        let same = |c: &&Campaign| splat::content::links::same_name(&c.name, name.trim());
        let same = others.find(same)?;
        Some(format!("You already have a “{}”.", same.name))
    }

    pub fn form_reason_words(&self) -> Option<&'static str> {
        let path = self.fields.path.trim();
        let unnamed = self.fields.name.trim().is_empty();
        if !path.is_empty() && !Path::new(path).is_absolute() {
            return Some("Enter the full folder path or choose a folder.");
        }
        match self.add_action() {
            _ if self.folder_unread() || matches!(self.folder, Folder::Checking(_)) => {
                return None;
            }
            AddAction::Add if unnamed && path.is_empty() => {
                return Some("Type a name to start a campaign, or open an existing folder.");
            }
            AddAction::Add => {}
            _ => return None,
        }
        if unnamed {
            Some("Enter a campaign name first.")
        } else {
            path.is_empty().then_some("Choose a folder first.")
        }
    }

    /// Return the chosen folder and the campaign in or below it. Stop if it changed.
    fn checked_folder(&mut self) -> Result<(PathBuf, Option<Campaign>), String> {
        let path = PathBuf::from(self.fields.path.trim())
            .canonicalize()
            .map_err(|_| "Choose an existing campaign folder.")?;
        let found = inspect(&path, None, &mut self.seen);
        if found.as_ref().ok().map(Option::as_ref) != Some(self.folder.campaign()) {
            self.folder_checked(found);
            return Err(self.form_error.take().unwrap_or_else(|| {
                "This campaign changed. Check the folder and name again.".into()
            }));
        }
        Ok((path, found?))
    }

    /// True when the form opened and linked an existing campaign.
    pub fn commit_form(&mut self) -> bool {
        self.form_error = None;
        self.save_form().unwrap_or_else(|error| {
            self.form_error = Some(error);
            false
        })
    }

    fn save_form(&mut self) -> Result<bool, String> {
        if self.folder.campaign().is_none() {
            make_folder(self.fields.path.trim(), &self.data)?;
        }
        let (path, found) = self.checked_folder()?;
        let linking = found.clone().filter(|_| self.open_link().is_some());
        let name = self.fields.name.trim();
        let new = || Campaign::local(Uuid::new_v4(), name, path);
        let mut campaign = found.unwrap_or_else(new);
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
        data.active_campaign_id = Some(id);
        let linked = linking.is_some();
        if let Some(before) = linking {
            self.save_link(data, before)?;
        } else {
            self.persist(data)?;
        }
        self.close_form();
        self.form_open = false;
        Ok(linked)
    }

    /// Give a campaign another name in place of `from`, the name that the DM saw.
    pub fn rename(&mut self, id: Uuid, from: &str, to: &str) -> Result<(), String> {
        let to = to.trim();
        if to.is_empty() {
            return Err("Type a name first.".into());
        }
        let before = self.campaign(id).map(|campaign| campaign.old_names.clone());
        let before = before.unwrap_or_default();
        // The notes of its sessions have the old name in the line of the date.
        let names = old_names_after(before.clone(), from, to);
        let wrote = self.set_name(id, from, to, names, None)?;
        let (old, new) = (from.to_owned(), to.to_owned());
        self.forms.done(
            id,
            format!("Renamed “{old}” to “{new}”."),
            format!("Undo rename {old}"),
            move |page| {
                page.set_name(id, &new, &old, before.clone(), wrote.as_ref())
                    .map(drop)
            },
        );
        Ok(())
    }

    /// Gives what it wrote in the file. With `undo` the lines come back that this change replaced.
    fn set_name(
        &mut self,
        id: Uuid,
        from: &str,
        to: &str,
        old_names: Vec<String>,
        undo: Option<&Change>,
    ) -> Result<Option<Change>, String> {
        let mut data = self.data.clone();
        let campaign = data.campaigns.iter_mut().find(|c| c.id == id);
        let campaign = campaign.ok_or("This campaign is not in Splat now.")?;
        if campaign.name != from {
            let now = &campaign.name;
            return Err(format!(
                "Another program gave this campaign the name “{now}”."
            ));
        }
        // An Undo puts the lines of the list back, and the save reads them.
        if undo.is_none() {
            campaign.old_names = old_names;
        } else if CampaignDocument::load(campaign)?.campaign.old_names != campaign.old_names {
            return Err("The old names changed. Undo is not available.".into());
        }
        campaign.name = to.into();
        self.save_metadata(data, undo)
    }

    /// Rename and Link each own only the lines they changed in one campaign.
    fn save_metadata(
        &mut self,
        data: UserData,
        undo: Option<&Change>,
    ) -> Result<Option<Change>, String> {
        let mut changes = self.manifest_changes(&data)?;
        if let Some((undo, now)) = undo.zip(changes.first_mut()) {
            let [before, after, held] = [&undo.before, &undo.after, &now.before]
                .map(|bytes| String::from_utf8_lossy(bytes.as_deref().unwrap_or_default()));
            now.after = Some(file_act::put_back(&before, &after, &held)?.into_bytes());
        }
        let wrote = changes.first().cloned();
        self.persist_with(data, changes)?;
        Ok(wrote)
    }

    /// Read a campaign in the folder that has it now.
    pub fn follow_folder(&mut self, id: Uuid, path: &Path) -> Result<(), String> {
        let found = discover_folder(path, Some(id))?.ok_or("This folder has no campaign.")?;
        if found.id != id {
            let name = found.name;
            return Err(format!("This folder has another campaign: {name}."));
        }
        let mut data = self.data.clone();
        let campaign = data.campaigns.iter_mut().find(|c| c.id == id);
        *campaign.ok_or("This campaign is not in Splat now.")? = found;
        self.persist(data)
    }

    /// Give the checked folder a new identity, and open it as a campaign of its own.
    pub fn register_copy(&mut self) {
        self.form_error = self.write_campaign_copy().err();
    }

    fn write_campaign_copy(&mut self) -> Result<(), String> {
        let (chosen, _) = self.checked_folder()?;
        let Folder::Copy(source) = &self.folder else {
            return Err("Check the copied folder first.".into());
        };
        let path = &source.path;
        self.data
            .check_folders(Some((path, FolderKind::Campaign)))?;
        self.check_settings(&self.data)?;
        let plan =
            PackageCopy::prepare_campaign(&chosen, source, &self.fields.name, &mut self.seen)?;
        let campaign = plan.campaign()?;
        let id = campaign.id;
        let mut data = self.data.clone();
        let before = data.active_campaign_id.replace(id);
        data.campaigns.push(campaign);
        self.save_registration(data, plan.changes())?;
        let copy = plan.completed();
        self.close_form();
        self.form_open = false;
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
                let changes = copy.campaign_undo_changes(page)?;
                page.save_registration(data, &changes)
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
            page.save_registration(data, &[])
        });
    }

    pub fn choose(&mut self, id: Option<Uuid>) {
        let mut data = self.data.clone();
        data.active_campaign_id = id;
        let Err(error) = self.persist(data) else {
            self.opened = true;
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
                self.replace_data(data);
                self.switch_error = None;
                self.error = None;
            }
            Err(error) => {
                self.reader = None;
                self.error = Some(error);
            }
        }
    }

    /// Read the name in each `Campaign.md` at the next poll: another app can have changed it.
    pub fn check_names(&mut self) {
        self.names_due = true;
    }

    /// Only a pending registration or its link holder takes the whole file.
    /// A name check on an open campaign keeps its link, even after a failed check.
    pub fn poll_names(&mut self, ctx: &crate::state_context::StateContext) {
        if std::mem::take(&mut self.names_due) {
            let files = self.held_manifests.get_mut();
            let waiting: HashSet<_> = self
                .pending
                .values()
                .filter_map(|pending| match pending {
                    Pending::Link { campaign, .. } => campaign.dndbeyond_campaign_id.as_deref(),
                    Pending::Unread => None,
                })
                .collect();
            for campaign in &self.data.campaigns {
                let id = campaign.id;
                let fault = self.manifest_errors.get(&id);
                let file = files.get(&id).map(|(file, _)| file.clone());
                if fault.is_none() && file.is_none() {
                    continue;
                }
                let whole = self.pending.contains_key(&id)
                    || campaign
                        .dndbeyond_campaign_id
                        .as_deref()
                        .is_some_and(|link| waiting.contains(link));
                let seen = fault.and_then(|fault| fault.seen);
                let file = file.filter(|_| fault.is_none());
                let campaign = campaign.clone();
                let read = ctx.background(move || match file {
                    Some(file) => name_in(campaign, &file, whole),
                    None => folder_again(campaign, seen, whole),
                });
                // A second return to the window can follow a repair before the first answer.
                let mut check = NameCheck::from(read);
                if whole {
                    check.take = NameUse::Whole;
                }
                self.names.insert(id, check);
            }
        }
        let mut found = Vec::new();
        let mut failed = Vec::new();
        self.names.retain(|_, check| {
            match check.answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                _ if check.take == NameUse::Answered => {}
                Ok(Ok(read)) => found.push(read),
                Ok(Err(Some(fault))) => failed.push(*fault),
                _ => {}
            }
            false
        });
        for (then, fault) in failed {
            if self.campaign(then.id) != Some(&then) {
                continue;
            }
            self.remember_fault(&then, fault);
        }
        if !found.is_empty() {
            self.take_names(found);
        }
    }

    fn take_names(&mut self, found: Vec<NameRead>) {
        let mut data = self.data.clone();
        for (then, read, words) in found {
            // A save since then has read the file itself.
            let Some(campaign) = data.campaigns.iter_mut().find(|now| **now == then) else {
                continue;
            };
            self.remember_file(then.id, words);
            self.pending.remove(&then.id);
            *campaign = read;
        }
        self.part_links(&mut data, &links(self.all()));
        if data.campaigns != self.data.campaigns {
            self.replace_data(data);
        }
    }

    /// Two files can have one link. The campaign that has the link in `had` keeps it, else the first
    /// one. The other one waits with its fault, and gets its link when that is free.
    fn part_links(&mut self, data: &mut UserData, had: &HashMap<Uuid, String>) {
        for campaign in &mut data.campaigns {
            if !self.manifest_errors.contains_key(&campaign.id)
                && let Some(Pending::Link {
                    campaign: whole, ..
                }) = self.pending.get(&campaign.id)
            {
                *campaign = whole.clone();
                self.pending.remove(&campaign.id);
            }
        }
        let mut order: Vec<_> = data.campaigns.iter_mut().collect();
        order.sort_by_key(|c| c.dndbeyond_campaign_id.as_ref() != had.get(&c.id));
        let mut holders = HashMap::new();
        for campaign in order {
            let Some(link) = campaign.dndbeyond_campaign_id.clone() else {
                continue;
            };
            let Some(other) = holders.insert(link.clone(), campaign.name.clone()) else {
                continue;
            };
            let why = format!(
                "{}: A D&D Beyond campaign can only be linked to one local campaign, and “{other}” has this link. Remove the link from “{other}”, or from this file.",
                campaign.path.display()
            );
            holders.insert(link, other);
            let bare = crate::persistence::registration(campaign.id, campaign.path.clone());
            let whole = std::mem::replace(campaign, bare);
            self.pending.insert(
                campaign.id,
                Pending::Link {
                    campaign: whole,
                    why,
                },
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reading_names(&self) -> bool {
        self.names_due || !self.names.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_names(&mut self) {
        let reads = self.names.values_mut();
        reads.for_each(|check| crate::state_context::wait_for_answer(&mut check.answer));
    }

    fn read_manifests(&mut self, data: &mut UserData) {
        self.manifest_errors.clear();
        self.pending.clear();
        let mut had = links(self.all());
        had.extend(links(&data.campaigns));
        for campaign in &mut data.campaigns {
            match read_manifest(campaign, None) {
                Ok(document) => {
                    self.remember_file(campaign.id, (document.path, document.text));
                    *campaign = document.campaign;
                }
                Err(failed) => {
                    let (_, fault) = *failed;
                    self.remember_fault(campaign, fault);
                    self.pending.insert(campaign.id, Pending::Unread);
                    *campaign =
                        crate::persistence::registration(campaign.id, campaign.path.clone());
                }
            }
        }
        self.part_links(data, &had);
    }

    pub fn confirmed_missing(&self, id: Uuid) -> bool {
        self.manifest_errors
            .get(&id)
            .is_some_and(|fault| matches!(fault.file, FileIssue::Missing { .. }))
    }

    pub fn occupied_restore_path(&self, id: Uuid) -> Option<&str> {
        match &self.manifest_errors.get(&id)?.file {
            FileIssue::Missing { occupied } => occupied.as_deref(),
            _ => None,
        }
    }

    fn answered(&mut self, id: Uuid) {
        if let Some(check) = self.names.get_mut(&id) {
            check.take = NameUse::Answered;
        }
    }

    fn remember_fault(&mut self, campaign: &Campaign, mut fault: Fault) {
        self.answered(campaign.id);
        // An error in another note can hide a plain note at the restore path.
        // Check the actual destination once, when either reader answers.
        if let FileIssue::Missing { occupied } = &mut fault.file {
            let path = self
                .held_path(campaign.id)
                .unwrap_or_else(|| "Campaign.md".into());
            if occupied.as_ref() != Some(&path) {
                *occupied =
                    matches!(campaign.path.join(&path).try_exists(), Ok(true)).then_some(path);
            }
        }
        self.manifest_errors.insert(campaign.id, fault);
    }

    pub fn needs_file_check(&self, id: Uuid) -> bool {
        self.manifest_errors.contains_key(&id) && !self.confirmed_missing(id)
    }

    pub fn remember_campaign_error(&mut self, campaign: &Campaign, error: &CampaignReadError) {
        if self
            .campaign(campaign.id)
            .is_some_and(|now| now.path == campaign.path)
        {
            let mut fault = Fault::new(campaign, error);
            if let Some(old) = self
                .manifest_errors
                .get(&campaign.id)
                .filter(|old| old.why == fault.why && old.file == fault.file)
            {
                fault.seen = old.seen;
            }
            self.remember_fault(campaign, fault);
        }
    }

    fn remember_file(&mut self, id: Uuid, words: (String, String)) {
        self.answered(id);
        self.refused_folder.take_if(|(owner, _, _)| *owner == id);
        self.manifest_errors.remove(&id);
        self.held_manifests.get_mut().insert(id, words);
    }

    pub fn remember_campaign_document(&mut self, document: &CampaignDocument) {
        let id = document.campaign.id;
        let Some(then) = self
            .campaign(id)
            .filter(|c| c.path == document.campaign.path)
        else {
            return;
        };
        let words = (document.path.clone(), document.text.clone());
        let check = self
            .names
            .get(&id)
            .filter(|check| check.take != NameUse::Answered);
        let whole = self.pending.contains_key(&id)
            || check.is_some_and(|check| check.take == NameUse::Whole);
        if whole || check.is_some() {
            // Packages can answer a pending registration even before a name check starts.
            let found = name_read(then.clone(), document.campaign.clone(), words, whole);
            self.take_names(vec![found]);
        } else {
            self.remember_file(id, words);
        }
    }

    /// Write the settings, and each manifest whose campaign changed, as one save.
    fn persist(&mut self, data: UserData) -> Result<(), String> {
        let changes = self.manifest_changes(&data)?;
        self.persist_with(data, changes)
    }

    fn manifest_changes(&self, data: &UserData) -> Result<Vec<Change>, String> {
        self.check_settings(data)?;
        let mut changes = Vec::new();
        for campaign in &data.campaigns {
            let previous = self.campaign(campaign.id);
            if previous != Some(campaign) {
                let change = CampaignDocument::metadata_change(campaign, previous)?;
                if change.before != change.after {
                    changes.push(change);
                }
            }
        }
        Ok(changes)
    }

    fn persist_with(&mut self, data: UserData, changes: Vec<Change>) -> Result<(), String> {
        if self.data.same_settings(&data) {
            crate::file_batch::apply(&changes)?;
        } else if let Some(store) = &mut self.store {
            store.save_with(&data, &changes)?;
        }
        self.saved(data);
        Ok(())
    }

    /// Registration changes can include the whole copy. Its manifest is already in the batch.
    fn save_registration<'a>(
        &mut self,
        data: UserData,
        changes: impl IntoIterator<Item = &'a Change<String, String>>,
    ) -> Result<(), String> {
        self.check_settings(&data)?;
        let store = self.store.as_mut().ok_or("Settings are unavailable.")?;
        store.save_with(&data, changes)?;
        self.saved(data);
        Ok(())
    }

    fn saved(&mut self, mut data: UserData) {
        self.read_manifests(&mut data);
        self.replace_data(data);
        self.switch_error = None;
        self.error = None;
    }

    fn replace_data(&mut self, data: UserData) {
        self.refused_folder
            .take_if(|(owner, _, _)| !data.campaigns.iter().any(|c| c.id == *owner));
        if self.data.active_campaign_id != data.active_campaign_id {
            self.acts.clear();
            self.links.clear();
            self.link_error = None;
            self.forms.clear();
            self.packages.clear();
        }
        let old = std::mem::replace(&mut self.data, data);
        self.reader = self
            .active_id()
            .and_then(|id| self.campaign(id))
            .map(|game| splat::content::keep_campaign_reader(&game.path, Some(game.id)));
        if self.data.modules != old.modules {
            self.package_readers = self
                .modules()
                .iter()
                .map(|module| splat::content::keep_campaign_reader(&module.path, None))
                .collect();
        }
        let ids = old.campaigns.iter().chain(&self.data.campaigns);
        for id in ids.map(|c| c.id).collect::<std::collections::HashSet<_>>() {
            let before = old.campaigns.iter().find(|c| c.id == id);
            let after = self.data.campaigns.iter().find(|c| c.id == id);
            if before != after {
                self.acts.changed(id);
            }
            if !before.zip(after).is_some_and(|(a, b)| {
                a.path == b.path && a.name == b.name && a.old_names == b.old_names
            }) {
                self.forms.changed(id);
            }
            let link = |c: Option<&Campaign>| c.map(|c| c.dndbeyond_campaign_id.clone());
            if link(before) != link(after) {
                self.links.changed(id);
            }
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

    pub fn held_path(&self, id: Uuid) -> Option<String> {
        self.held_manifests
            .borrow()
            .get(&id)
            .map(|(path, _)| path.clone())
    }

    pub fn checking_name(&self, id: Uuid) -> bool {
        self.names
            .get(&id)
            .is_some_and(|check| check.take != NameUse::Answered)
    }

    pub fn file_to_check(&self, id: Uuid) -> Option<&str> {
        match &self.manifest_errors.get(&id)?.file {
            FileIssue::Check(path) => Some(path),
            _ => None,
        }
    }

    /// A replacement directory alone does not bring the campaign back.
    /// The DM may have given Campaign.md another name.
    pub fn manifest_missing(&self, campaign: &Campaign) -> bool {
        if self.manifest_errors.contains_key(&campaign.id)
            && self.file_to_check(campaign.id).is_none()
        {
            return self.confirmed_missing(campaign.id);
        }
        let files = self.held_manifests.borrow();
        let name = self
            .file_to_check(campaign.id)
            .or_else(|| files.get(&campaign.id).map(|(name, _)| name.as_str()))
            .unwrap_or("Campaign.md");
        matches!(campaign.path.join(name).try_exists(), Ok(false))
    }

    /// Write a missing Campaign.md: the words Splat last read, or a new one.
    pub fn write_campaign_again(&mut self, campaign: &Campaign) -> Result<CampaignWrite, String> {
        self.check_manifest_target(campaign)?;
        let held = self.held_manifests.get_mut().get(&campaign.id).cloned();
        let from_copy = held.is_some();
        let (path, text) = match held {
            Some(held) => held,
            None => {
                let document = CampaignDocument::new(campaign)?;
                (document.path, document.text)
            }
        };
        let entry = splat::content::Entry::parse(&path, &text)?;
        let restored = crate::content_workspace::campaign_metadata(&entry, &campaign.path)?;
        if let Some(id) = &restored.dndbeyond_campaign_id
            && self
                .linked_campaign(id)
                .is_some_and(|other| other.id != campaign.id)
        {
            return Err(OTHER_LINK.into());
        }
        let write = ManifestWrite::restore_campaign(campaign, &path, &text)?;
        self.reload_from_disk();
        Ok(if from_copy {
            CampaignWrite::Restored(write)
        } else {
            CampaignWrite::Created(write)
        })
    }

    pub fn undo_campaign_write(
        &mut self,
        campaign: &Campaign,
        write: &CampaignWrite,
    ) -> Result<(), String> {
        self.check_manifest_target(campaign)?;
        let (CampaignWrite::Restored(write) | CampaignWrite::Created(write)) = write;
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
        let before = c.clone();
        c.dndbeyond_campaign_id = remote;
        c.dndbeyond_campaign_name = name;
        if c.dndbeyond_campaign_id == before.dndbeyond_campaign_id {
            return self.persist(data);
        }
        self.save_link(data, before)
    }

    /// Both a direct choice and Open and link record the file they actually wrote.
    fn save_link(&mut self, data: UserData, before: Campaign) -> Result<(), String> {
        let wrote = self.save_metadata(data, None)?;
        self.link_error = None;
        let id = before.id;
        let (Some(saved), Some(wrote)) = (self.campaign(id).cloned(), wrote) else {
            return Ok(());
        };
        self.links.done(
            id,
            "Campaign link saved.",
            "Undo link campaign",
            move |page| {
                let mut data = page.data.clone();
                let current = data
                    .campaigns
                    .iter_mut()
                    .find(|c| c.id == id)
                    .filter(|c| c.dndbeyond_campaign_id == saved.dndbeyond_campaign_id)
                    .ok_or("The campaign link changed. Reload before undoing.")?;
                // A refresh may have updated the label of this same link.
                let mut undo = wrote.clone();
                if current.dndbeyond_campaign_name != saved.dndbeyond_campaign_name {
                    let after = String::from_utf8_lossy(wrote.after.as_deref().unwrap_or_default());
                    let mut refreshed = saved.clone();
                    refreshed
                        .dndbeyond_campaign_name
                        .clone_from(&current.dndbeyond_campaign_name);
                    undo.after = Some(
                        CampaignDocument::with_metadata(&after, &refreshed, Some(&saved))?
                            .into_bytes(),
                    );
                }
                current
                    .dndbeyond_campaign_id
                    .clone_from(&before.dndbeyond_campaign_id);
                current
                    .dndbeyond_campaign_name
                    .clone_from(&before.dndbeyond_campaign_name);
                page.save_metadata(data, Some(&undo)).map(drop)
            },
        );
        Ok(())
    }

    pub(crate) fn cache_remote_name(
        &mut self,
        id: Uuid,
        remote: &str,
        name: &str,
    ) -> Result<(), String> {
        if self
            .linked_campaign(remote)
            .is_some_and(|c| c.id == id && c.dndbeyond_campaign_name.as_deref() != Some(name))
        {
            self.write_link(id, Some(remote.into()), Some(name.into()))?;
        }
        Ok(())
    }

    /// A registration alone cannot say whether its file has a link. A failed
    /// name check after a good read leaves the known link in place.
    pub fn link_known(&self, id: Uuid) -> bool {
        !self.pending.contains_key(&id)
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

    /// An act on a package waits while the list has something other than what the DM saw.
    pub fn still_registered(&self, id: Uuid, seen: Option<&Module>) -> Result<(), String> {
        match self.registered_module(id) == seen {
            true => Ok(()),
            false => {
                Err("Your list of packages changed. Check the folder of this one again.".into())
            }
        }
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
        self.check_package(&module.path, None)?;
        self.restore_module(module, None)
    }

    /// Read the current manifest, which the DM can rename or edit outside Splat.
    fn module_namespace(module: &Module) -> Option<(String, PathBuf)> {
        let folder = splat::content::read_folder(&module.path).ok()?;
        let manifest = folder
            .entries
            .iter()
            .find(|entry| entry.kind == "package" && entry.id == module.id)?;
        let namespace = manifest.fields.get("splat_namespace")?.as_str()?;
        Some((namespace.to_owned(), module.path.join(&manifest.path)))
    }

    fn namespace_owner(&self, namespace: &str, moving: Option<Uuid>) -> Option<PathBuf> {
        self.modules()
            .iter()
            .filter(|known| Some(known.id) != moving)
            .filter_map(Self::module_namespace)
            .find_map(|(name, path)| (name == namespace).then_some(path))
    }

    pub(crate) fn check_package(&self, path: &Path, namespace: Option<&str>) -> Result<(), String> {
        self.data.check_folders(Some((path, FolderKind::Package)))?;
        if let Some(namespace) = namespace
            && let Some(owner) = self.namespace_owner(namespace, None)
        {
            return Err(format!(
                "{} already uses the namespace {namespace}. Choose another package name.",
                owner.display()
            ));
        }
        self.check_settings(&self.data)
    }

    pub fn restore_module(
        &mut self,
        module: Module,
        expected: Option<&Module>,
    ) -> Result<(), String> {
        self.still_registered(module.id, expected)?;
        // Undo can restore a missing location, but never a different package.
        if module
            .path
            .try_exists()
            .map_err(splat_content::file_fault::on_read(&module.path))?
        {
            module.check_identity().map_err(|why| match expected {
                Some(current) => format!(
                    "{why} Splat kept “{}” in {}.",
                    current.name,
                    current.path.display()
                ),
                None => why,
            })?;
        }
        if let Some((namespace, file)) = Self::module_namespace(&module)
            && let Some(owner) = self.namespace_owner(&namespace, Some(module.id))
        {
            return Err(format!(
                "Cannot add {}. The namespace {namespace} belongs to {}. To replace that package, open Manage packages… in Library and choose Remove from Splat. Its files stay on disk.",
                file.display(),
                owner.display()
            ));
        }
        self.persist(self.with_module(module))
    }

    pub(crate) fn register_copy_module<'a>(
        &mut self,
        module: Module,
        namespace: Option<&str>,
        changes: impl IntoIterator<Item = &'a Change<String, String>>,
    ) -> Result<(), String> {
        self.check_package(&module.path, namespace)?;
        self.still_registered(module.id, None)?;
        self.save_registration(self.with_module(module), changes)
    }

    fn with_module(&self, module: Module) -> UserData {
        let mut data = self.data.clone();
        data.unregistered_modules
            .retain(|known| known.id != module.id);
        data.modules.retain(|known| known.id != module.id);
        data.modules.push(module);
        data
    }

    pub fn rename_module(&mut self, id: Uuid, name: String) -> Result<(), String> {
        let mut data = self.data.clone();
        let module = data
            .modules
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or("This package is no longer in Splat.")?;
        module.name = name;
        self.persist(data)
    }

    pub fn unregister_module(&mut self, module: &Module) -> Result<(), String> {
        self.unregister_module_with(module, &[])
    }

    pub(crate) fn unregister_module_with(
        &mut self,
        module: &Module,
        changes: &[Change<String, String>],
    ) -> Result<(), String> {
        let id = module.id;
        self.still_registered(id, Some(module))?;
        let mut data = self.data.clone();
        data.unregistered_modules.retain(|known| known.id != id);
        data.unregistered_modules.push(module.clone());
        data.modules.retain(|m| m.id != id);
        self.save_registration(data, changes)
    }
}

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

fn links(campaigns: &[Campaign]) -> HashMap<Uuid, String> {
    let link = |c: &Campaign| Some((c.id, c.dndbeyond_campaign_id.clone()?));
    campaigns.iter().filter_map(link).collect()
}

/// The first read and a retry keep the same error, path and stamp together.
fn read_manifest(
    campaign: &Campaign,
    seen: Option<u64>,
) -> Result<CampaignDocument, Box<(Campaign, Fault)>> {
    let folder = campaign.read_folder();
    let read = folder
        .as_deref()
        .map_err(Clone::clone)
        .map_err(crate::content_workspace::CampaignReadError::from)
        .and_then(|folder| CampaignDocument::read_in(campaign, folder));
    read.map_err(|error| {
        let mut fault = Fault::new(campaign, &error);
        fault.seen = seen.filter(|_| folder.is_ok_and(|f| f.read_all()));
        Box::new((campaign.clone(), fault))
    })
}

/// Only read the folder if the known file no longer identifies a sound campaign.
fn name_in(campaign: Campaign, file: &str, whole: bool) -> NameAnswer {
    match CampaignDocument::read(&campaign, file) {
        Ok(read) => Ok(name_read(
            campaign,
            read.campaign,
            (read.path, read.text),
            whole,
        )),
        Err(_) => folder_again(campaign, None, whole),
    }
}

fn name_read(
    campaign: Campaign,
    mut found: Campaign,
    words: (String, String),
    whole: bool,
) -> NameRead {
    if !whole {
        found
            .dndbeyond_campaign_id
            .clone_from(&campaign.dndbeyond_campaign_id);
        found
            .dndbeyond_campaign_name
            .clone_from(&campaign.dndbeyond_campaign_name);
    }
    (campaign, found, words)
}

/// Reads the folder of a campaign with a fault, when a file in it is not as it was in `seen`. A file
/// that Splat could not read can answer later and look the same, so such a folder is read each time.
fn folder_again(campaign: Campaign, seen: Option<u64>, whole: bool) -> NameAnswer {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    let walked = splat::content::walk_files(&campaign.path, &mut |file| {
        let path = file.ok();
        let meta = path.as_ref().and_then(|path| path.metadata().ok());
        let stamp = meta.map(|meta| (meta.len(), meta.modified().ok()));
        (path, stamp).hash(&mut hash);
    });
    let now = walked.ok().map(|()| hash.finish());
    if now.is_some() && now == seen {
        return Err(None);
    }
    let read = read_manifest(&campaign, now)?;
    Ok(name_read(
        campaign,
        read.campaign,
        (read.path, read.text),
        whole,
    ))
}

fn discover_folder(path: &Path, id: Option<Uuid>) -> Result<Option<Campaign>, String> {
    inspect(path, id, &mut SeenCampaigns::default())
}

fn inspect(
    path: &Path,
    id: Option<Uuid>,
    seen: &mut SeenCampaigns,
) -> Result<Option<Campaign>, String> {
    let root = path
        .canonicalize()
        .map_err(splat_content::file_fault::on_read(path))?;
    if root.parent().is_none() || !root.is_dir() {
        return Err("Choose a campaign folder inside a drive.".into());
    }
    CampaignDocument::find(&root, id, seen)
}

fn make_folder(path: &str, data: &UserData) -> Result<(), String> {
    let path = Path::new(path);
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
    fn only_the_open_campaign_keeps_its_ownership_checks() {
        use splat::content::{
            campaign_paths, check_campaign_note, read_folder, work::folders_walked,
        };
        use std::fs;
        use std::sync::Arc;

        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("settings.json");
        let mut campaigns = Campaigns::at(settings.clone());
        for name in ["North", "South"] {
            campaigns.add_folder(name, &temp.path().join(name));
        }
        let north = campaigns.all()[0].clone();
        let south = campaigns.active_campaign().unwrap();
        let path = "NPCs/Odo.md";
        let check = |game: &Campaign| check_campaign_note(&game.path, game.id, path);
        let packages = || {
            for i in 0..64 {
                let package = temp.path().join(format!("Package {i}"));
                fs::create_dir_all(&package).unwrap();
                read_folder(&package).unwrap();
            }
        };
        let still_open = |game: &Campaign| {
            let known = campaign_paths(&game.path, game.id, path).unwrap();
            known.check_destination(path).unwrap();
            let kept = Arc::downgrade(&known);
            drop(known);
            packages();
            assert!(kept.upgrade().is_some(), "forgot {}", game.name);
            let walks = folders_walked();
            check(game).unwrap();
            assert_eq!(folders_walked(), walks, "reread {}", game.name);
            kept
        };

        // A sync can empty a known manifest before the next save.
        let other = south.path.join("NPCs/Game.md");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::copy(north.path.join("Campaign.md"), &other).unwrap();
        let catalogue = south.read_folder().unwrap();
        assert!(check(&south).is_err());
        let module =
            crate::library::create_module(&temp.path().join("Rules"), "Rules", "rules").unwrap();
        campaigns.register_module(module.clone()).unwrap();
        let owner = crate::library::Owner::Package(module.clone());
        let nested = module.path.join("NPCs/Game.md");
        fs::create_dir(nested.parent().unwrap()).unwrap();
        fs::copy(&other, &nested).unwrap();
        let protected = || {
            owner
                .checked_file(path)
                .is_err_and(|why| why.contains(path))
        };
        assert!(protected(), "North owns the folder inside Rules");
        fs::write(&nested, "").unwrap();
        fs::write(&other, "").unwrap();
        packages();
        assert!(protected(), "other folder reads released NPCs in Rules");
        assert!(
            check(&south).is_err_and(|why| why.contains(path)),
            "an empty manifest still belongs to North"
        );
        drop(catalogue);
        packages();
        assert!(check(&south).is_err(), "only the open campaign remains");
        fs::remove_file(&other).unwrap();
        campaigns.reload_from_disk();
        assert!(campaigns.writable);
        let previous = still_open(&south);
        assert!(protected(), "reloading the same list forgot North in Rules");
        let kept = Arc::downgrade(&read_folder(&module.path).unwrap());
        campaigns.unregister_module(&module).unwrap();

        campaigns.remove_from_splat(south.id);
        assert_eq!(campaigns.active_id(), Some(north.id));
        let north_reader = still_open(&north);
        assert!(
            kept.upgrade().is_none(),
            "a removed package kept its reader"
        );
        assert!(previous.upgrade().is_none(), "Undo kept South open");
        let undo = campaigns.acts.of(south.id).unwrap().id;
        assert_eq!(
            design::acts::undo(&mut campaigns, |c| &mut c.acts, undo),
            None
        );
        assert_eq!(campaigns.active_id(), Some(south.id));
        let old_folder = still_open(&south);
        assert!(north_reader.upgrade().is_none(), "North is closed");

        let moved = temp.path().join("Moved");
        fs::rename(&south.path, &moved).unwrap();
        campaigns.follow_folder(south.id, &moved).unwrap();
        let moved = campaigns.active_campaign().unwrap();
        assert_ne!(moved.path, south.path);
        still_open(&moved);
        assert!(old_folder.upgrade().is_none(), "the old path is closed");
        drop(campaigns);
        let mut campaigns = Campaigns::at(settings.clone());
        let before = still_open(&moved);
        let saved = fs::read(&settings).unwrap();
        fs::write(&settings, "{").unwrap();
        campaigns.reload_from_disk();
        assert_eq!(campaigns.active_id(), None);
        packages();
        assert!(before.upgrade().is_none(), "failed reload kept the reader");
        fs::write(&settings, saved).unwrap();
        campaigns.reload_from_disk();
        assert_eq!(campaigns.active_id(), Some(moved.id));
        let last = still_open(&moved);
        campaigns.choose(None);
        assert_eq!(campaigns.active_id(), None);
        packages();
        assert!(last.upgrade().is_none(), "the campaign is closed");

        // Add can find a copy inside the chosen folder. Keep what that first check saw,
        // even while unrelated readers use the cache and sync empties the inner manifest.
        let vault = temp.path().join("Vault");
        let copy = vault.join("Again");
        let game = copy.join("NPCs/Game.md");
        let note = copy.join(path);
        let text = crate::library::note_text("Odo", "rule", None);
        fs::create_dir_all(copy.join("NPCs")).unwrap();
        fs::copy(north.path.join("Campaign.md"), copy.join("Campaign.md")).unwrap();
        fs::copy(moved.path.join("Campaign.md"), &game).unwrap();
        fs::write(&note, &text).unwrap();
        campaigns.set_form_path(&vault.to_string_lossy());
        campaigns.set_form_name("Again");
        let inspect = |page: &mut Campaigns| {
            page.inspect_folder(&Default::default());
            page.wait_for_folder();
        };
        inspect(&mut campaigns);
        assert!(campaigns.error().unwrap().contains("Again/NPCs/Game.md"));
        fs::write(&game, "").unwrap();
        // Only the local form saw Game.md. An import can offer the same copy.
        let saved = fs::read(&settings).unwrap();
        campaigns.begin_import("1", "Elsewhere");
        campaigns.set_form_path(&copy.to_string_lossy());
        inspect(&mut campaigns);
        assert_eq!(campaigns.add_action(), AddAction::Link);
        campaigns.commit_form();
        assert!(campaigns.copy_offer());
        campaigns.register_copy();
        assert_eq!(
            fs::read_to_string(&note).unwrap(),
            text,
            "import changed Odo"
        );
        assert_eq!(fs::read(&settings).unwrap(), saved);
        assert!(campaigns.error().unwrap().contains("NPCs/Game.md"));
        packages();
        campaigns.leave_form();
        inspect(&mut campaigns);
        campaigns.commit_form();
        assert!(campaigns.copy_offer());
        campaigns.register_copy();
        assert_eq!(fs::read_to_string(&note).unwrap(), text);
        assert!(campaigns.error().unwrap().contains("Again/NPCs/Game.md"));
        assert_eq!(campaigns.active_id(), None);
        // Discard can be undone. Keep the same check while Undo waits and once
        // it restores this folder. A different open form cannot take the result.
        campaigns.cancel_form();
        let clear = campaigns.forms.of("local").unwrap().id;
        let undo = |page: &mut Campaigns| design::acts::undo(page, |c| &mut c.forms, clear);
        campaigns.begin_import("1", "Elsewhere");
        assert!(undo(&mut campaigns).is_some());
        campaigns.leave_form();
        packages();
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(campaigns.form_words(), ("Again", vault.to_str().unwrap()));
        packages();
        inspect(&mut campaigns);
        campaigns.commit_form();
        campaigns.register_copy();
        assert_eq!(
            fs::read_to_string(&note).unwrap(),
            text,
            "Undo clear lost the other campaign"
        );
        assert!(campaigns.error().unwrap().contains("Again/NPCs/Game.md"));
        assert_eq!(campaigns.active_id(), None);
        fs::write(&game, "An ordinary note.").unwrap();
        // A refusal can ask the DM to pick a more specific folder. A later
        // check of the parent must protect the same files, too.
        let ward = note.with_file_name("Ward.md");
        let odo = crate::content_workspace::note_id(&text).unwrap();
        let link = crate::content_workspace::patch_fields(
            &crate::library::note_text("Ward", "rule", None),
            &[("splat_requires", Some(vec![odo.to_string()].into()))],
        )
        .unwrap();
        fs::write(&ward, &link).unwrap();
        let before = campaigns.all().to_vec();
        for (from, to, file) in [(&vault, &copy, "One.md"), (&copy, &vault, "Two.md")] {
            let other = game.with_file_name(file);
            fs::copy(moved.path.join("Campaign.md"), &other).unwrap();
            campaigns.set_form_path("");
            campaigns.set_form_path(&from.to_string_lossy());
            inspect(&mut campaigns);
            assert!(campaigns.error().unwrap().contains(file));
            fs::write(&other, "").unwrap();
            if from == &copy {
                campaigns.set_form_path(&temp.path().join("Package 0").to_string_lossy());
                inspect(&mut campaigns);
            }
            packages();
            campaigns.set_form_path(&to.to_string_lossy());
            inspect(&mut campaigns);
            campaigns.commit_form();
            assert!(campaigns.copy_offer());
            campaigns.register_copy();
            assert_eq!(fs::read_to_string(&ward).unwrap(), link, "lost {file}");
            assert_eq!(fs::read_to_string(&note).unwrap(), text);
            assert!(fs::read(&other).unwrap().is_empty());
            assert_eq!(campaigns.all(), before);
            assert_eq!(campaigns.active_id(), None);
            assert!(campaigns.error().unwrap().contains(file));
            fs::remove_file(other).unwrap();
        }
        // A second campaign beside the copy prevents the choice while both are visible.
        // Once only the copy can be chosen, the sibling's claim stays outside it.
        let beside = vault.join("Again Old/Game.md");
        fs::create_dir(beside.parent().unwrap()).unwrap();
        fs::copy(moved.path.join("Campaign.md"), &beside).unwrap();
        campaigns.register_copy();
        assert!(campaigns.error().unwrap().contains("Again Old/Game.md"));
        fs::write(&beside, "").unwrap();
        inspect(&mut campaigns);
        campaigns.commit_form();
        #[cfg(unix)]
        {
            // A readable registration can still be impossible to replace. No copy file
            // should move, even temporarily, as that ends earlier Undos for those files.
            use std::os::unix::fs::PermissionsExt;
            let watched = splat_campaign::changes::Receipt::watch(&note);
            let manifest = copy.join("Campaign.md");
            let original = fs::read(&manifest).unwrap();
            let permissions = fs::metadata(temp.path()).unwrap().permissions();
            fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o555)).unwrap();
            campaigns.register_copy();
            fs::set_permissions(temp.path(), permissions).unwrap();
            assert!(campaigns.error().unwrap().contains("settings.json"));
            assert!(campaigns.copy_offer());
            assert_eq!(campaigns.all(), before);
            assert_eq!(campaigns.active_id(), None);
            assert_eq!(fs::read(&settings).unwrap(), saved);
            assert_eq!(fs::read(&manifest).unwrap(), original);
            assert_eq!(fs::read_to_string(&note).unwrap(), text);
            assert_eq!(fs::read_to_string(&ward).unwrap(), link);
            assert!(!watched.ended(), "a failed registration rewrote the copy");
        }
        campaigns.register_copy();
        assert!(fs::read(&beside).unwrap().is_empty());
        assert_eq!(
            campaigns.active_campaign().unwrap().path,
            copy.canonicalize().unwrap()
        );
        assert_eq!(fs::read_to_string(&game).unwrap(), "An ordinary note.");
        assert_ne!(fs::read_to_string(&note).unwrap(), text);
        let closed = Arc::downgrade(&read_folder(&vault).unwrap());
        packages();
        assert!(closed.upgrade().is_none(), "the form kept its reader");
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
    fn a_damaged_campaign_id_in_a_subfolder_is_not_a_missing_file() {
        use crate::{content_workspace::Catalogue, library::note_text};
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("Vault");
        let home = Campaign::local(Uuid::new_v4(), "Home", &root);
        let mut store = Store::at(temp.path().join("settings.json"));
        let mut data = store.load().unwrap();
        data.campaigns.push(home.clone());
        data.active_campaign_id = Some(home.id);
        store.save(&data).unwrap();

        // The first read after a restart has no earlier ID for this path.
        let admin = root.join("Admin/Campaign.md");
        let original = CampaignDocument::new(&home).unwrap().text;
        let damaged = original.replacen(&home.id.to_string(), "broken", 1);
        fs::create_dir_all(admin.parent().unwrap()).unwrap();

        // An ID can rule out a missing file on the first read without making it safe to open.
        let typo = original.replace("splat_kind: campaign", "splat_kind: campain");
        let other = typo.replacen(&home.id.to_string(), &Uuid::new_v4().to_string(), 1);
        for (name, text, missing) in [
            ("Quiet Harbor.md", &typo, false),
            ("Campaign.md", &typo, false),
            ("Weather.md", &other, true),
        ] {
            let file = root.join(name);
            fs::write(&file, text).unwrap();
            let advice = "Change splat_kind from “campain” to “campaign”.";
            let generic = crate::content_workspace::repair_problem(name, text)
                .0
                .unwrap();
            assert!(!generic.contains(advice), "no campaign selected");
            let folder = home.read_folder().unwrap();
            let error = CampaignDocument::read_in(&home, &folder).unwrap_err();
            assert_eq!(error.can_choose_folder(), missing, "{name}: {error:?}");
            assert!(!error.can_restore_at_free_path(), "{name}");
            assert_eq!(error.repair(), None, "{name}");
            let why = error.message();
            assert_eq!(why, format!("{name}: {}", folder.errors[0].message));
            assert_eq!(why.contains(advice), !missing, "{why}");
            assert_eq!(fs::read_to_string(&file).unwrap(), *text);
            fs::remove_file(file).unwrap();
        }

        fs::write(&admin, &damaged).unwrap();
        fs::write(root.join("Inn.md"), note_text("Inn", "creature", None)).unwrap();
        fs::write(
            root.join("Admin/Cat.md"),
            note_text("Cat", "creature", None),
        )
        .unwrap();

        let mut games = Campaigns::open(store);
        let active = games.active_campaign().unwrap();
        let folder = active.read_folder().unwrap();
        assert!(folder.note("Inn.md").is_some());
        assert!(folder.note("Admin/Cat.md").is_none());
        assert!(!games.holds_manifest(home.id));
        let error = Catalogue::load_with_document(&[], &active).err().unwrap();
        let write = games.write_campaign_again(&active);
        assert!(
            !root.join("Campaign.md").exists(),
            "wrote a second manifest"
        );
        assert_eq!(fs::read_to_string(&admin).unwrap(), damaged);
        assert!(
            error.contains("Admin/Campaign.md") && error.contains("splat_id"),
            "{error}"
        );
        assert_eq!(write.err().unwrap(), error);
        assert!(games.manifest_error(home.id).unwrap().contains(&error));
        assert!(!games.manifest_missing(&active));
        let catalogue = Catalogue::load(&[], Some(&active)).unwrap();
        assert_eq!(catalogue.errors, [error]);

        fs::write(&admin, &original).unwrap();
        games.reload_from_disk();
        assert!(games.manifest_error(home.id).is_none());
        assert_eq!(games.active_campaign(), Some(home.clone()));
        assert!(home.read_folder().unwrap().note("Admin/Cat.md").is_some());

        let repair = || {
            let folder = home.read_folder().unwrap();
            let error = CampaignDocument::read_in(&home, &folder).err().unwrap();
            error.repair().map(|fault| fault.path.clone())
        };
        let typo = original.replace("splat_kind: campaign", "splat_kind: Campaign");
        fs::write(&admin, &typo).unwrap();
        assert_eq!(
            repair().as_deref(),
            Some("Admin/Campaign.md"),
            "mistyped kind"
        );
        let changed = typo.replacen(&home.id.to_string(), &Uuid::new_v4().to_string(), 1);
        fs::write(&admin, changed).unwrap();
        assert_eq!(repair(), None, "the ID changed too");
        let item = original.replace("splat_kind: campaign", "splat_kind: item");
        fs::write(&admin, item).unwrap();
        assert_eq!(repair(), None, "an item with the same ID");
        let item = "---\nsplat_kind: item\nsplat_name: Lantern\n---\n";
        fs::write(&admin, item).unwrap();
        assert_eq!(repair(), None, "an item replaced the known campaign");

        // A known owner takes precedence over a file without an ID at the root.
        let root_file = root.join("Harbor.md");
        fs::write(&root_file, &damaged).unwrap();
        fs::write(&admin, original.replace("splat_schema:", "splat_schema: [")).unwrap();
        assert_eq!(repair().as_deref(), Some("Admin/Campaign.md"));
        fs::remove_file(&admin).unwrap();
        assert_eq!(repair().as_deref(), Some("Harbor.md"));

        let copy = root.join("Campaign.md");
        fs::write(&copy, &damaged).unwrap();
        assert_eq!(repair(), None, "two possible campaign files");
        fs::remove_file(&copy).unwrap();

        // The file can lose its type while its old claim still protects the folder.
        fs::write(&root_file, item).unwrap();
        assert_eq!(repair(), None, "an item replaced the damaged campaign");
        let other = original.replacen(&home.id.to_string(), &Uuid::new_v4().to_string(), 1);
        fs::write(&root_file, other).unwrap();
        assert_eq!(repair(), None, "a different campaign");
        fs::write(&root_file, &damaged).unwrap();
        assert_eq!(repair(), None, "another campaign still owns this file");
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
        // The name can stay the same while a save or Packages reads newer words.
        let ctx = crate::state_context::StateContext::new();
        let waiting = |campaigns: &mut Campaigns| {
            let release = ctx.hold_next_answer();
            campaigns.check_names();
            campaigns.poll_names(&ctx);
            assert!(release());
        };
        std::fs::remove_file(&path).unwrap();
        waiting(&mut campaigns);
        std::fs::write(&path, &text).unwrap();
        campaigns.choose(Some(campaign.id));
        campaigns.poll_names(&ctx);
        assert_eq!(campaigns.active_campaign().as_ref(), Some(&campaign));
        assert!(
            !campaigns.confirmed_missing(campaign.id),
            "the save saw the repair"
        );
        waiting(&mut campaigns);
        let text = format!("{text}\nLatest words read by the Campaign page.\n");
        std::fs::write(&path, &text).unwrap();
        campaigns.remember_campaign_document(&CampaignDocument::load(&campaign).unwrap());
        campaigns.poll_names(&ctx);
        assert_eq!(campaigns.held_manifests.get_mut()[&campaign.id].1, text);
        std::fs::remove_file(&path).unwrap();
        campaigns.reload_from_disk();
        assert!(!path.exists());
        assert!(
            campaigns
                .manifest_error(campaign.id)
                .unwrap()
                .contains("Campaign.md is missing")
        );
        assert!(campaigns.holds_manifest(campaign.id));
        let missing = campaigns.active_campaign().unwrap();
        assert_eq!(missing.dndbeyond_campaign_id, None);
        // Packages can be the first reader after a repair, before another focus check.
        std::fs::write(&path, &text).unwrap();
        campaigns.remember_campaign_document(&CampaignDocument::load(&campaign).unwrap());
        assert_eq!(campaigns.active_campaign().unwrap(), campaign);
        std::fs::remove_file(&path).unwrap();
        campaigns.reload_from_disk();
        assert!(campaigns.write_campaign_again(&campaign).is_err());
        // An editor can create a note after the last check and before the press.
        std::fs::write(&path, "Keep this note.").unwrap();
        let why = campaigns.write_campaign_again(&missing).err().unwrap();
        assert!(
            why.contains("Campaign.md") && why.contains("Move or rename"),
            "{why}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Keep this note.");
        std::fs::remove_file(&path).unwrap();
        let write = campaigns.write_campaign_again(&missing).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert_eq!(campaigns.active_campaign().as_ref(), Some(&campaign));
        assert!(campaigns.manifest_error(campaign.id).is_none());
        campaigns.undo_campaign_write(&campaign, &write).unwrap();
        assert!(!path.exists());
        assert_eq!(campaigns.active_campaign().as_ref(), Some(&missing));
        assert!(campaigns.manifest_error(campaign.id).is_some());
        let other = campaign.path.join("Old/Campaign.md");
        std::fs::create_dir(other.parent().unwrap()).unwrap();
        let words = crate::library::note_text("Old", "campaign", Some("old"));
        std::fs::write(&other, &words).unwrap();
        let moved = path.with_file_name("Home.md");
        std::fs::write(&moved, &text).unwrap();
        assert!(campaigns.write_campaign_again(&missing).is_err());
        assert!(!path.exists());
        std::fs::remove_file(moved).unwrap();
        let write = campaigns.write_campaign_again(&missing).unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), words);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        let outside = format!("{text}\nOutside notes.\n");
        std::fs::write(&path, &outside).unwrap();
        assert!(campaigns.undo_campaign_write(&campaign, &write).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), outside);
    }
    #[test]
    fn undo_link_restores_omitted_properties_and_keeps_other_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        campaigns.add_folder("North", dir.path());
        let id = campaigns.active_id().unwrap();
        let file = dir.path().join("Campaign.md");
        let original = std::fs::read_to_string(&file).unwrap();
        let compact = original
            .replace("splat_dndbeyond_campaign_id: null\n", "")
            .replace("splat_dndbeyond_campaign_name: null\n", "");
        assert!(!compact.contains("splat_dndbeyond_campaign_"));
        std::fs::write(&file, &compact).unwrap();
        campaigns.reload_from_disk();
        let mut account = crate::dndbeyond::DndBeyond::listed_for_test(&[("42", "Salt")]);
        account.choose_link(&mut campaigns, Some("42".into()));
        assert_eq!(
            campaigns
                .active_campaign()
                .unwrap()
                .dndbeyond_campaign_id
                .as_deref(),
            Some("42")
        );
        campaigns.cache_remote_name(id, "42", "Coast").unwrap();
        let undo = campaigns.links.of(id).unwrap().id;
        let undo = |page: &mut Campaigns| design::acts::undo(page, |c| &mut c.links, undo);
        let linked = std::fs::read_to_string(&file).unwrap();
        let changed = linked.replace("Coast", "Outside");
        assert_ne!(changed, linked);
        std::fs::write(&file, &changed).unwrap();
        assert!(undo(&mut campaigns).is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), changed);
        std::fs::write(&file, format!("{linked}\nWind from the east.\n")).unwrap();
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{compact}\nWind from the east.\n")
        );
    }

    #[test]
    fn undo_clear_import_keeps_the_other_import() {
        let mut campaigns = Campaigns::default();
        campaigns.begin_import("12", "Given");
        campaigns.cancel_form();
        assert!(
            campaigns.forms.of("import-12").is_none(),
            "no edits to discard"
        );
        campaigns.begin_import("12", "Given");
        campaigns.set_form_name("Local title");
        campaigns.set_form_path("Planned folder");
        campaigns.cancel_form();
        let discarded = campaigns
            .forms
            .of("import-12")
            .expect("Undo for the edited import")
            .id;
        campaigns.begin_import("34", "Other");
        campaigns.set_form_name("Other draft");
        assert_eq!(
            design::acts::undo(&mut campaigns, |c| &mut c.forms, discarded),
            None
        );
        assert_eq!(campaigns.import_id(), Some("12"));
        assert_eq!(campaigns.form_words(), ("Local title", "Planned folder"));
        assert!(
            !campaigns.poll_folder(),
            "restoring the draft cannot submit it"
        );
        campaigns.begin_import("34", "Other");
        assert_eq!(campaigns.form_words().0, "Other draft");
        campaigns.leave_form();
    }

    #[test]
    fn a_new_name_replaces_only_the_name_that_the_dm_saw() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        for name in ["North", "South"] {
            campaigns.set_form_name(name);
            campaigns.set_form_path(&dir.path().join(name).to_string_lossy());
            campaigns.save_form().unwrap();
        }
        // The Undo of a cleared form leaves the form that is open now.
        campaigns.set_form_name("Local draft");
        campaigns.cancel_form();
        let clear = campaigns.forms.of("local").unwrap().id;
        campaigns.begin_import("12", "Given");
        crate::design::acts::undo(&mut campaigns, |c| &mut c.forms, clear);
        assert_eq!(campaigns.form_words().0, "Given");
        campaigns.cancel_form();

        let [north, south] = [0, 1].map(|at: usize| campaigns.all()[at].clone());
        let manifest = north.path.join("Campaign.md");
        let saved = |campaigns: &Campaigns| {
            let read = CampaignDocument::load(&campaigns.all()[0]).unwrap();
            read.campaign.name
        };
        let undo = |campaigns: &mut Campaigns| {
            let id = campaigns.forms.of(north.id).unwrap().id;
            crate::design::acts::undo(campaigns, |c| &mut c.forms, id)
        };
        assert!(campaigns.rename(north.id, "North", "  ").is_err());
        // The file keeps the names from before, and the Undo gives its exact words back.
        let words = std::fs::read_to_string(&manifest).unwrap();
        campaigns.rename(north.id, "North", "Ash").unwrap();
        campaigns.rename(north.id, "Ash", "Elm").unwrap();
        let old = |campaigns: &Campaigns| campaigns.all()[0].old_names.clone();
        campaigns.reload_from_disk();
        assert_eq!(old(&campaigns), ["North", "Ash"]);
        campaigns.rename(north.id, "Elm", "North").unwrap();
        assert_eq!(old(&campaigns), ["Ash", "Elm"], "not the name it has");
        std::fs::write(&manifest, &words).unwrap();
        campaigns.reload_from_disk();
        campaigns.rename(north.id, "North", " Ash ").unwrap();
        assert_eq!(saved(&campaigns), "Ash");
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), words);
        // The link and its cached name can each change without taking the local name's Undo.
        campaigns
            .write_link(north.id, Some("12".into()), Some("Sea".into()))
            .unwrap();
        campaigns.rename(north.id, "North", "Ash").unwrap();
        campaigns
            .cache_remote_name(north.id, "12", "Coast")
            .unwrap();
        assert!(
            campaigns.forms.of(north.id).is_some(),
            "refresh ended Undo rename"
        );
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(saved(&campaigns), "North");
        assert!(old(&campaigns).is_empty());
        assert_eq!(
            campaigns.all()[0].dndbeyond_campaign_name.as_deref(),
            Some("Coast")
        );
        campaigns.rename(north.id, "North", "Ash").unwrap();
        campaigns.write_link(north.id, None, None).unwrap();
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), words);

        // The DM can write the list too, or one name as a text. A rename leaves the rows there.
        let row = "\n  - 1492 # the first";
        for (by_hand, name, after) in [
            (row, "1492", "\n  - 1492 # the first\n  - North\n"),
            (" 1492", "1492", "\n- 1492\n- North\n"),
            (" The Reach", "The Reach", "\n- The Reach\n- North\n"),
            (
                " [\n  The Reach\n]",
                "The Reach",
                "\n- The Reach\n- North\n",
            ),
            (
                " The Reach # the first",
                "The Reach",
                " # the first\n- The Reach\n- North\n",
            ),
            (
                " [ # the first\n  The Reach\n]",
                "The Reach",
                " # the first\n- The Reach\n- North\n",
            ),
        ] {
            let line = format!("splat_name: North\nsplat_old_names:{by_hand}\n");
            let words = words.replace("splat_name: North\n", &line);
            std::fs::write(&manifest, &words).unwrap();
            campaigns.reload_from_disk();
            campaigns.rename(north.id, "North", "Ash").unwrap();
            assert_eq!(old(&campaigns), [name, "North"]);
            let read = || std::fs::read_to_string(&manifest).unwrap();
            let list = format!("splat_old_names:{after}splat_");
            assert!(read().contains(&list), "{}", read());
            // The words that came after the rename stay.
            std::fs::write(&manifest, read() + "\nA storm comes.\n").unwrap();
            assert_eq!(undo(&mut campaigns), None);
            assert_eq!(read(), format!("{words}\nA storm comes.\n"));
        }
        // A comment that cannot stay in its place stops the rename.
        let list = "splat_name: North\nsplat_old_names: [\n  The Reach # the first\n]\n";
        let commented = words.replace("splat_name: North\n", list);
        std::fs::write(&manifest, &commented).unwrap();
        campaigns.reload_from_disk();
        let why = campaigns.rename(north.id, "North", "Ash").unwrap_err();
        assert!(why.contains("(splat_old_names) in Campaign.md"), "{why}");
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), commented);
        std::fs::write(&manifest, &words).unwrap();
        campaigns.reload_from_disk();
        campaigns.rename(north.id, "North", "Ash").unwrap();
        let renamed = std::fs::read_to_string(&manifest).unwrap();
        let more = renamed.replace("\n- North\n", "\n- North\n- Far North\n");
        assert_ne!(more, renamed);
        std::fs::write(&manifest, more).unwrap();
        let why = undo(&mut campaigns);
        let gone = "The old names changed. Undo is not available.";
        assert_eq!(why.as_deref(), Some(gone));
        std::fs::write(&manifest, renamed).unwrap();
        // Another program writes a name: it stays, before and after Splat reads it.
        let words = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, words.replace("Ash", "Outside")).unwrap();
        assert!(campaigns.rename(north.id, "Ash", "Mine").is_err());
        campaigns.reload_from_disk();
        assert!(campaigns.forms.of(north.id).is_none(), "nothing to undo");
        assert!(campaigns.rename(north.id, "Ash", "Mine").is_err());
        assert_eq!(saved(&campaigns), "Outside");
        campaigns.rename(north.id, "Outside", "Mine").unwrap();
        assert_eq!(saved(&campaigns), "Mine");
        assert_eq!(undo(&mut campaigns), None);
        assert_eq!(saved(&campaigns), "Outside");

        let away = dir.path().join("away");
        std::fs::rename(&north.path, &away).unwrap();
        assert!(campaigns.rename(north.id, "Outside", "Mine").is_err());
        let why = "This folder has another campaign: South.";
        let refused = campaigns.follow_folder(north.id, &south.path);
        assert_eq!(refused, Err(why.into()));
        // A folder above the campaign: the campaign gets the folder of its own file, and two files
        // with its ID stop. Nothing is written above it.
        let above = dir.path().join("above");
        let moved = above.join("2026/North");
        std::fs::create_dir_all(above.join("2026")).unwrap();
        std::fs::rename(&away, &moved).unwrap();
        // A plain note is no note of Splat, so it does not make this folder the campaign's own.
        std::fs::write(above.join("README.md"), "---\ntags: [dnd]\n---\nMine.\n").unwrap();
        campaigns.follow_folder(north.id, &above).unwrap();
        let moved = moved.canonicalize().unwrap();
        assert_eq!(campaigns.all()[0].path, moved);
        let text = std::fs::read_to_string(moved.join("Campaign.md")).unwrap();
        let other = text.replace(&north.id.to_string(), &Uuid::new_v4().to_string());
        for (name, text) in [("Copy", &text), ("Other", &other)] {
            std::fs::create_dir(above.join(name)).unwrap();
            std::fs::write(above.join(name).join("Campaign.md"), text).unwrap();
        }
        let two = campaigns.follow_folder(north.id, &above).unwrap_err();
        assert!(
            two.starts_with("This folder has more than one campaign: ")
                && two.ends_with(" Choose the folder of one campaign."),
            "{two}"
        );
        assert!(
            two.contains("Copy") && two.contains("North") && !two.contains("Other"),
            "{two}"
        );
        // No folder has one campaign alone when a campaign is inside the folder of another one.
        for (inner, way) in [
            (
                "Old/Campaign.md",
                "The folder of Campaign.md holds the folder Old. Move Old to another place.",
            ),
            (
                "Campaign 2.md",
                "Move Campaign.md to a folder outside this one.",
            ),
        ] {
            let nest = dir.path().join("nest");
            std::fs::create_dir_all(nest.join("Old")).unwrap();
            std::fs::write(nest.join("Campaign.md"), &text).unwrap();
            std::fs::write(nest.join(inner), &other).unwrap();
            let why = discover_folder(&nest, None).unwrap_err();
            assert!(why.ends_with(way), "{why}");
            std::fs::remove_dir_all(&nest).unwrap();
        }
        // One copy is in the folder of the other: no choice of a folder parts them.
        let inner = above.join("Copy/Old");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(inner.join("Campaign.md"), &text).unwrap();
        for folder in [&above, &above.join("Copy")] {
            let nested = campaigns.follow_folder(north.id, folder).unwrap_err();
            assert!(
                nested.ends_with("Keep one file, and move or delete the other."),
                "{nested}"
            );
            assert!(
                nested.contains("Old") && !nested.contains("North"),
                "{nested}"
            );
        }
        std::fs::remove_dir_all(above.join("Copy")).unwrap();
        // A package folder is no campaign folder.
        let package = dir.path().join("package");
        crate::library::create_module(&package, "Den", "den").unwrap();
        let why = campaigns.follow_folder(north.id, &package).unwrap_err();
        assert_eq!(
            why,
            "This folder has a package: Package.md. Choose another folder for the campaign."
        );
        // The chosen folder is the campaign itself when a note of Splat lies beside the inner folder.
        // Its own file that Splat cannot read stops the choice.
        let world = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Inn\n---\n",
            Uuid::new_v4()
        );
        let session = format!("---\nsession_id: {}\n---\n", Uuid::new_v4());
        let broken = "---\nsplat_id: [\n---\n";
        let timeline = "---\ntimeline_version: 3\n---\n";
        let kept = [
            ("Admin", "World/Inn.md", world.as_str()),
            ("Admin", "Sessions/One.md", &session),
            ("Admin", "Sessions/Timeline.md", timeline),
            ("Backup", "World/Inn.md", &world),
            ("Backup", "Campaign.md", broken),
        ]
        .map(|(inner, note, words)| {
            let vault = dir.path().join("vault");
            let note = vault.join(note);
            for (file, words) in [
                (vault.join(inner).join("Campaign.md"), &*text),
                (note, words),
            ] {
                splat_campaign::file_batch::outside::create(file, words).unwrap();
            }
            let followed = campaigns.follow_folder(north.id, &vault);
            let vault = vault.canonicalize().unwrap();
            let path = campaigns.all()[0].path.clone();
            std::fs::remove_dir_all(&vault).unwrap();
            match followed {
                Ok(()) => path.strip_prefix(vault).unwrap().display().to_string(),
                Err(why) => why.split(": ").next().unwrap().to_owned(),
            }
        });
        assert_eq!(kept, ["", "", "", "", "Campaign.md"]);
        // A loose note beside a campaign and a separate package does not make their parent
        // a campaign. Without the loose note, the campaign still opens in its own folder.
        let vault = dir.path().join("mixed");
        let inner = vault.join("North");
        let loose = vault.join("Inn.md");
        splat_campaign::file_batch::outside::create(inner.join("Campaign.md"), &text).unwrap();
        crate::library::create_module(&vault.join("Rules"), "Rules", "rules").unwrap();
        splat_campaign::file_batch::outside::create(loose.clone(), &world).unwrap();
        for id in [None, Some(north.id)] {
            let found = discover_folder(&vault, id);
            assert!(
                found.is_err(),
                "the parent has a separate package: {found:?}"
            );
            assert!(found.unwrap_err().contains("Rules/Package.md"));
        }
        std::fs::remove_file(loose).unwrap();
        let found = discover_folder(&vault, None).unwrap().unwrap();
        assert_eq!(found.path, inner.canonicalize().unwrap());
        campaigns.follow_folder(north.id, &above).unwrap();
        assert_eq!(campaigns.all()[0].path, moved);
        assert_eq!(std::fs::read_dir(&above).unwrap().count(), 3);
        assert_eq!(saved(&campaigns), "Outside");
        // The form finds the one campaign in a folder in the same way.
        std::fs::remove_dir_all(&moved).unwrap();
        campaigns.set_form_path(&above.to_string_lossy());
        campaigns.save_form().unwrap_err();
        campaigns.save_form().unwrap();
        let added = campaigns.active_campaign().unwrap().path;
        assert_eq!(added, above.join("Other").canonicalize().unwrap());
        assert_eq!(std::fs::read_dir(&above).unwrap().count(), 3);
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
        // A different file name is valid even in a campaign that is not open.
        let moved = folders[1].join("Quiet Harbor.md");
        std::fs::rename(&other, &moved).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(
            !campaigns.manifest_missing(&campaigns.all()[1]),
            "the renamed file still belongs to South"
        );
        let changed = of_south.replace("campaign_id: null", "campaign_id: '78'");
        assert_ne!(changed, of_south);
        std::fs::write(&other, &changed).unwrap();
        std::fs::remove_file(&moved).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(!campaigns.manifest_missing(&campaigns.all()[1]));
        assert_eq!(campaigns.all()[1].dndbeyond_campaign_id, None);
        assert_eq!(campaigns.held_manifests.get_mut()[&ids[1]].1, changed);
        std::fs::remove_file(&other).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(campaigns.manifest_missing(&campaigns.all()[1]));
        assert_eq!(campaigns.held_manifests.get_mut()[&ids[1]].1, changed);
        std::fs::write(&other, &of_south).unwrap();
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
            if change == "another id" {
                let why = campaigns.manifest_error(ids[0]).unwrap_or_default();
                assert!(why.contains("Campaign.md") && why.contains("ID"), "{why}");
                assert!(!campaigns.manifest_missing(&campaigns.all()[0]));
            }
        }
        let discovered = CampaignDocument::discover(&folders[0]).unwrap().unwrap();
        assert_eq!(discovered.dndbeyond_campaign_id.as_deref(), Some("12"));
        assert_eq!(campaigns.all()[0].dndbeyond_campaign_id, None);
        // An unrelated unreadable note cannot become the campaign repair target.
        let note = folders[0].join("A note.md");
        std::fs::write(&note, [0xff]).unwrap();
        let linked = std::fs::read_to_string(&file).unwrap();
        let damaged = linked.replace("campaign_id: '12'", "campaign_id: bad");
        assert_ne!(linked, damaged);
        std::fs::write(&file, &damaged).unwrap();
        assert_eq!(back(&mut campaigns), "Linked, South");
        let why = campaigns.manifest_error(ids[0]).unwrap_or_default();
        assert!(
            why.contains("Campaign.md") && why.contains("D&D Beyond"),
            "{why}"
        );
        assert_eq!(campaigns.file_to_check(ids[0]), Some("Campaign.md"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
        // A new focus check must supersede the failed answer waiting for the next poll.
        let release = ctx.hold_next_answer();
        campaigns.check_names();
        campaigns.poll_names(&ctx);
        assert!(release());
        let repaired = linked.replace("splat_name: Linked", "splat_name: Repaired");
        std::fs::write(&file, &repaired).unwrap();
        assert_eq!(back(&mut campaigns), "Repaired, South");
        assert_eq!(campaigns.manifest_error(ids[0]), None);
        assert_eq!(campaigns.all()[0].dndbeyond_campaign_id, None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), repaired);
        assert_eq!(std::fs::read(&note).unwrap(), [0xff]);
        std::fs::remove_file(note).unwrap();
        std::fs::write(&file, &linked).unwrap();
        assert_eq!(back(&mut campaigns), "Linked, South");
        let link = Some("34".into());
        let refused = campaigns.write_link(ids[0], link, None).unwrap_err();
        assert!(refused.contains("changed on disk"), "{refused}");

        let away = dir.path().join("away");
        std::fs::rename(&folders[0], &away).unwrap();
        assert_eq!(back(&mut campaigns), "Linked, South", "no folder");
        std::fs::rename(&away, &folders[0]).unwrap();
        // The copy that a repair writes has the last words, also those that came after the name.
        let more = named("Fourth\nsplat_old_names: [North]") + "\nA storm comes.\n";
        std::fs::write(&file, &more).unwrap();
        assert_eq!(back(&mut campaigns), "Fourth, South");
        // Splat on another machine gave it that name. The old one came along, so a name from here
        // is no fault.
        assert_eq!(campaigns.all()[0].old_names, ["North"]);
        campaigns.rename(ids[0], "Fourth", "Mine").unwrap();
        std::fs::write(&file, &more).unwrap();
        assert_eq!(back(&mut campaigns), "Fourth, South");
        std::fs::remove_file(&file).unwrap();
        let north = campaigns.all()[0].clone();
        campaigns.write_campaign_again(&north).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), more);

        // A save during the read has the last word: the answer for North comes after it.
        std::fs::write(&file, named("Fifth")).unwrap();
        let late = name_in(north, "Campaign.md", false).expect("the name before the save");
        let (send, answer) = mpsc::channel();
        campaigns.names.insert(ids[0], answer.into());
        campaigns.reload_from_disk();
        campaigns.rename(ids[0], "Fifth", "Mine").unwrap();
        send.send(Ok(late)).unwrap();
        campaigns.poll_names(&ctx);
        assert_eq!(campaigns.all()[0].name, "Mine");
        let saved = std::fs::read_to_string(&file).unwrap();
        assert_eq!(campaigns.held_manifests.get_mut()[&ids[0]].1, saved);
        // A fault stays until the file reads again. Then the campaign takes all of the file.
        std::fs::remove_file(&file).unwrap();
        campaigns.reload_from_disk();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(campaigns.manifest_error(ids[0]).is_some());
        let sixth = named("Sixth").replace("campaign_id: null", "campaign_id: '56'");
        std::fs::write(&file, sixth).unwrap();
        assert_eq!(back(&mut campaigns), "Sixth, South");
        assert_eq!(campaigns.manifest_error(ids[0]), None, "the error ends");
        let link = campaigns.all()[0].dndbeyond_campaign_id.as_deref();
        assert_eq!(link, Some("56"));
        // Another campaign took its link meanwhile: the fault stays, and the DM can go on.
        let words = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        campaigns.reload_from_disk();
        let link = Some("56".into());
        campaigns.write_link(ids[1], link, None).unwrap();
        std::fs::write(&file, words).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        let fault = campaigns.manifest_error(ids[0]).unwrap();
        let holder = "only be linked to one local campaign, and “South” has this link";
        assert!(fault.contains(holder), "{fault}");
        let previous = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(campaigns.manifest_missing(&campaigns.all()[0]));
        std::fs::write(&file, previous).unwrap();
        assert_eq!(back(&mut campaigns), "North, South");
        assert!(campaigns.manifest_error(ids[0]).unwrap().contains(holder));
        // A folder that did not change since its fault is not read again.
        std::fs::write(folders[0].join("Copy.md"), std::fs::read(&file).unwrap()).unwrap();
        let north = crate::persistence::registration(ids[0], folders[0].clone());
        let folder_again = |campaign: Campaign, seen| {
            let mut reading = Campaigns::default();
            let id = campaign.id;
            reading.data.campaigns.push(campaign);
            reading.manifest_errors.insert(
                id,
                Fault {
                    seen,
                    ..Default::default()
                },
            );
            back(&mut reading);
            reading
                .manifest_errors
                .get(&id)
                .map_or(Ok(()), |f| Err(f.seen))
        };
        let seen = folder_again(north.clone(), None).err().unwrap();
        assert!(seen.is_some());
        let walks = splat::content::work::folders_walked;
        let before = walks();
        assert_eq!(folder_again(north.clone(), seen).err(), Some(seen));
        assert_eq!(walks(), before);
        std::fs::remove_file(folders[0].join("Copy.md")).unwrap();
        assert!(folder_again(north.clone(), seen).is_ok());
        // A file that no program can read now answers later with the same size and time.
        #[cfg(unix)]
        for (mode, answer) in [(0o000, Some(None)), (0o644, None)] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&file, mode).unwrap();
            assert_eq!(folder_again(north.clone(), None).err(), answer);
        }
        // Another campaign is opened, or all files are read again: the two files have the link.
        let link = |campaigns: &Campaigns, at: usize| {
            let link = &campaigns.all()[at].dndbeyond_campaign_id;
            (link.clone(), campaigns.manifest_error(ids[at]).is_some())
        };
        let taken = Some("56".to_owned());
        let double = [(None, true), (taken.clone(), false)];
        for open in [1, 0, 1] {
            campaigns.choose(Some(ids[open]));
            assert_eq!(campaigns.active_id(), Some(ids[open]));
            assert_eq!([0, 1].map(|at| link(&campaigns, at)), double);
        }
        campaigns.reload_from_disk();
        assert_eq!([0, 1].map(|at| link(&campaigns, at)), double);
        assert!(campaigns.writable, "one link stops only its own campaign");
        assert_eq!(back(&mut campaigns), "North, South");
        // The other link goes by hand, and the campaign gets its own.
        let words = std::fs::read_to_string(&other).unwrap();
        let free = words.replace("campaign_id: '56'", "campaign_id: null");
        assert_ne!(free, words);
        std::fs::write(&other, free).unwrap();
        assert_eq!(back(&mut campaigns), "Sixth, South");
        let single = [(taken, false), (None, false)];
        assert_eq!([0, 1].map(|at| link(&campaigns, at)), single);
    }
    #[test]
    fn unregistering_writes_no_campaign_file_and_finding_a_folder_restores_one_registration() {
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
        let file = campaign.path.join("Campaign.md");
        // The campaign uses the package, under a label of the DM.
        let mut before = std::fs::read_to_string(&file).unwrap();
        let list = before.rfind("- [x] ").unwrap();
        before.insert_str(list, &format!("- [x] My marches ^{}\n", package.id));
        std::fs::write(&file, &before).unwrap();
        campaigns.unregister_module(&package).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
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
