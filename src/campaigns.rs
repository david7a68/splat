use crate::{
    content_workspace::CampaignDocument,
    design::{self, memo::Revised},
    persistence::{Campaign, FolderKind, Store, UserData},
};
use std::{collections::HashMap, path::PathBuf, sync::mpsc};
use uuid::Uuid;
struct Removal {
    campaign: Campaign,
    at: usize,
    opened: Option<Option<Uuid>>,
    before: Vec<u8>,
    written: Vec<u8>,
}
type DetailEdits = (Option<String>, Option<String>);
enum FormOwner {
    Local,
    Details(Uuid),
    Import { id: String, name: String },
}
enum Folder {
    Unchecked,
    Checking(mpsc::Receiver<Result<Option<Campaign>, String>>),
    Failed(String),
    New,
    Open(Campaign),
    Copy(Revised<Campaign>),
}

impl Folder {
    fn campaign(&self) -> Option<&Campaign> {
        match self {
            Self::New | Self::Unchecked | Self::Checking(_) | Self::Failed(_) => None,
            Self::Open(campaign) => Some(campaign),
            Self::Copy(campaign) => Some(campaign),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddAction {
    Check,
    Checking,
    Add,
    Open,
    Link,
}

impl AddAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Check => "Check folder",
            Self::Checking => "Checking…",
            Self::Add => "Add campaign",
            Self::Open => "Open campaign",
            Self::Link => "Open and link",
        }
    }
}

pub struct Campaigns {
    store: Option<Store>,
    data: UserData,
    module_positions: Revised<HashMap<Uuid, usize>>,
    error: Option<String>,
    form_error: Option<String>,
    switch_error: Option<String>,
    manifest_errors: std::collections::BTreeMap<Uuid, String>,
    selection_draft: Option<Uuid>,
    held_manifests: std::cell::RefCell<std::collections::BTreeMap<Uuid, (String, String)>>,
    writable: bool,
    owner: FormOwner,
    held_details: std::collections::BTreeMap<Uuid, DetailEdits>,
    focus_name: bool,
    form_open: bool,
    add_name: String,
    add_path: String,
    add_suggested: bool,
    cleared: Option<Revised<(String, String, bool)>>,
    name: String,
    path: String,
    pub acts: design::Acts<Self>,
    pub links: design::Acts<Self>,
    pub details: design::Acts<Self>,
    pub added: Option<(Uuid, String)>,
    copies: HashMap<Uuid, std::rc::Rc<crate::content_workspace::PackageCopy>>,
    imports: HashMap<String, (String, String)>,
    folder: Folder,
    suggested_path: bool,
    pub wants_encounters: bool,
}

pub fn folder_labels<'a>(
    folders: impl Iterator<Item = (&'a str, &'a std::path::Path)> + Clone + 'a,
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
                    format!("{} · {name}", suffix.display())
                }
                _ => name.to_owned(),
            },
        )
}

fn index_modules(modules: &[crate::persistence::Module]) -> Revised<HashMap<Uuid, usize>> {
    Revised::new(
        modules
            .iter()
            .enumerate()
            .map(|(at, module)| (module.id, at))
            .collect(),
    )
}
pub(crate) const NO_CAMPAIGN_COPY: &str = "Campaign.md is missing, and Splat has no copy. You can write a new one with the default packages.";

impl Default for Campaigns {
    fn default() -> Self {
        let mut result = Self::from_data(None, UserData::default(), false);
        match Store::user() {
            Ok(store) => {
                result.store = Some(store);
                result.reload();
            }
            Err(error) => result.error = Some(error),
        }
        result
    }
}

impl Campaigns {
    pub fn labeled_packages(&self) -> impl Iterator<Item = (&crate::persistence::Module, String)> {
        let packages = self.modules();
        packages.iter().zip(folder_labels(
            packages.iter().map(|m| (m.name.as_str(), m.path.as_path())),
        ))
    }

    pub fn labeled_campaigns(&self) -> impl Iterator<Item = (&Campaign, String)> {
        let campaigns = self.all();
        campaigns.iter().zip(folder_labels(
            campaigns
                .iter()
                .map(|c| (c.name.as_str(), c.path.as_path())),
        ))
    }

    fn from_data(store: Option<Store>, data: UserData, writable: bool) -> Self {
        Self {
            store,
            module_positions: index_modules(&data.modules),
            data,
            error: None,
            form_error: None,
            switch_error: None,
            manifest_errors: Default::default(),
            held_manifests: Default::default(),
            selection_draft: Default::default(),
            writable,
            owner: FormOwner::Local,
            held_details: Default::default(),
            focus_name: false,
            form_open: false,
            add_name: String::new(),
            add_path: String::new(),
            add_suggested: false,
            cleared: None,
            name: String::new(),
            path: String::new(),
            acts: Default::default(),
            details: Default::default(),
            links: Default::default(),
            added: None,
            copies: Default::default(),
            imports: Default::default(),
            folder: Folder::New,
            suggested_path: false,
            wants_encounters: false,
        }
    }

    fn hold_form(&mut self) {
        self.end_copy_offer();
        self.form_error = None;
        self.folder = Folder::New;
        let suggested = std::mem::take(&mut self.suggested_path);
        match &self.owner {
            FormOwner::Import { id, .. } => {
                self.imports.insert(
                    id.clone(),
                    (
                        std::mem::take(&mut self.name),
                        std::mem::take(&mut self.path),
                    ),
                );
            }
            FormOwner::Details(id) => {
                if let Some((name, path)) = self.details_edits() {
                    let fields = (name.map(str::to_owned), path.map(str::to_owned));
                    self.held_details.insert(*id, fields);
                }
            }
            FormOwner::Local => {
                self.add_suggested = suggested;
                self.add_name = std::mem::take(&mut self.name);
                self.add_path = std::mem::take(&mut self.path);
            }
        }
    }

    pub fn begin_import(&mut self, id: &str, name: &str) {
        self.hold_form();
        self.owner = FormOwner::Import {
            id: id.into(),
            name: name.into(),
        };
        self.focus_name = true;
        if let Some(words) = self.imports.remove(id) {
            (self.name, self.path) = words;
            self.folder = Folder::Unchecked;
            return;
        }
        self.path.clear();
        self.name = name.into();
        self.suggest_folder();
    }

    fn suggest_folder(&mut self) {
        let name = self.name.trim();
        if name.is_empty() || matches!(name, "." | "..") {
            if self.suggested_path {
                self.path.clear();
            }
            return;
        }
        let parent = self
            .data
            .campaigns
            .first()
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
            self.path = candidate.to_string_lossy().into_owned();
            self.suggested_path = true;
            self.folder = Folder::New;
        }
    }

    pub fn add_action(&self) -> AddAction {
        match self.folder {
            Folder::Checking(_) => AddAction::Checking,
            Folder::Failed(_) => AddAction::Check,
            Folder::Unchecked
                if !self.suggested_path && std::path::Path::new(self.path.trim()).is_absolute() =>
            {
                AddAction::Check
            }
            Folder::Open(_) if self.open_link().is_some() => AddAction::Link,
            Folder::Open(_) | Folder::Copy(_) => AddAction::Open,
            _ => AddAction::Add,
        }
    }

    pub fn inspect_folder(&mut self, ctx: &crate::state_context::StateContext) {
        if self.editing().is_some() || self.add_action() != AddAction::Check {
            return;
        }
        self.form_error = None;
        let path = PathBuf::from(self.path.trim());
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

    pub fn poll_folder(&mut self) {
        if let Folder::Checking(job) = &self.folder {
            match job.try_recv() {
                Ok(result) => self.folder_checked(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.folder_checked(Err("The folder check stopped. Try again.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_folder(&mut self) {
        if let Folder::Checking(job) = &self.folder {
            self.folder_checked(job.recv().unwrap());
        }
    }

    fn folder_checked(&mut self, result: Result<Option<Campaign>, String>) {
        self.folder = match result {
            Ok(Some(campaign)) if self.conflicting_link(&campaign) => {
                Folder::Failed(OTHER_LINK.into())
            }
            Ok(Some(campaign)) => Folder::Open(campaign),
            Ok(None) => Folder::New,
            Err(error) => Folder::Failed(error),
        };
    }

    fn conflicting_link(&self, campaign: &Campaign) -> bool {
        matches!(&self.owner, FormOwner::Import { id, .. }
            if campaign.dndbeyond_campaign_id.is_some() && !links_to(campaign, id))
    }

    fn folder_error(&self) -> Option<&str> {
        match &self.folder {
            Folder::Failed(error) => Some(error),
            _ => self.form_error.as_deref(),
        }
    }

    fn end_copy_offer(&mut self) {
        if let Folder::Copy(source) = &self.folder {
            self.folder = Folder::Open((**source).clone());
            self.form_error = None;
        }
    }

    fn list_result(&mut self, error: Option<String>) {
        self.end_copy_offer();
        self.error = error;
    }

    pub fn copy_offer(&self) -> Option<design::memo::Revision> {
        match &self.folder {
            Folder::Copy(source) => Some(source.revision()),
            _ => None,
        }
    }

    fn check_folder(&mut self, path: &std::path::Path) -> Result<Option<Campaign>, String> {
        let found = match discover_folder(path) {
            Ok(found) => found,
            Err(error) => {
                if self.editing().is_none() {
                    self.folder_checked(Err(error.clone()));
                }
                return Err(error);
            }
        };
        if self.editing().is_none() && found.as_ref() != self.folder.campaign() {
            self.end_copy_offer();
            self.folder_checked(Ok(found));
            self.suggested_path = false;
            return Err("This campaign changed. Check the folder and name again.".into());
        }
        Ok(found)
    }

    pub(crate) fn pause_import(&mut self) {
        if self.import_open() {
            self.hold_form();
            self.clear_form();
        }
    }

    pub fn cancel_import(&mut self) {
        if self.import_open() {
            self.clear_form();
        }
    }

    fn save_form(&mut self) -> Result<Option<Campaign>, String> {
        self.end_copy_offer();
        let adding = self.editing().is_none();
        if adding && self.folder.campaign().is_none() {
            make_folder(self.path.trim(), &self.data)?;
        }
        let path = PathBuf::from(self.path.trim())
            .canonicalize()
            .map_err(|_| "Choose an existing campaign folder.")?;
        let found = self.check_folder(&path)?;
        if self.editing().is_some() && found.is_none() {
            return Err("Choose the folder containing this campaign’s manifest.".into());
        }
        let linking = found
            .as_ref()
            .filter(|_| self.open_link().is_some())
            .cloned();
        let mut campaign = found.unwrap_or_else(|| {
            Campaign::local(
                self.editing().unwrap_or_else(Uuid::new_v4),
                self.name.trim(),
                path,
            )
        });
        if let Some(id) = self.editing() {
            if campaign.id != id {
                return Err("This folder belongs to another campaign.".into());
            }
            if self.details_edits().is_some_and(|(name, _)| name.is_some()) {
                campaign.name = self.name.trim().into();
            }
        }
        if self.conflicting_link(&campaign) {
            return Err(OTHER_LINK.into());
        }
        if let FormOwner::Import { id, name } = &self.owner {
            campaign.dndbeyond_campaign_id = Some(id.clone());
            campaign.dndbeyond_campaign_name = Some(name.clone());
        }
        let mut data = self.data.clone();
        let existing = data.campaigns.iter_mut().find(|c| c.id == campaign.id);
        let reopening = existing.is_some();
        if let Some(old) = existing {
            if old
                .path
                .canonicalize()
                .ok()
                .is_some_and(|path| path != campaign.path)
            {
                if let Folder::Open(source) = &self.folder {
                    self.folder = Folder::Copy(Revised::new(source.clone()));
                }
                return Err(format!(
                    "This campaign is already in Splat. Adding the copy in {} changes its heading, gives its notes new IDs, updates references and removes its D&D Beyond link. The original stays as it is.",
                    campaign.path.display()
                ));
            }
            *old = campaign.clone();
        } else {
            data.campaigns.push(campaign.clone());
        }
        if adding {
            data.active_campaign_id = Some(campaign.id);
        }
        self.persist(data)?;
        self.clear_form();
        if adding {
            self.form_open = false;
            if linking.is_none() {
                let verb = if reopening { "Opened" } else { "Added" };
                let name = self.campaign_label(campaign.id).unwrap_or(campaign.name);
                self.added = Some((campaign.id, format!("{verb} “{name}”.")));
            }
        }
        Ok(linking)
    }

    pub(crate) fn check_copy_folder(&self, root: &std::path::Path) -> Result<(), String> {
        self.data
            .check_folders(Some((root, FolderKind::Campaign)))?;
        self.check_settings(&self.data)
    }

    fn require_writable(&self) -> Result<(), String> {
        if self.writable {
            Ok(())
        } else {
            Err("Reload valid campaign settings before saving.".into())
        }
    }

    fn check_settings(&self, data: &UserData) -> Result<(), String> {
        self.require_writable()?;
        self.store
            .as_ref()
            .ok_or("Settings are unavailable.")?
            .check_save(data)
    }

    fn write_campaign_copy(&mut self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Check the copied folder and name first.".into());
        }
        let path = PathBuf::from(self.path.trim())
            .canonicalize()
            .map_err(|_| "Choose an existing campaign folder.")?;
        let found = self
            .check_folder(&path)?
            .ok_or("Choose a copied campaign folder first.")?;
        if !self
            .data
            .campaigns
            .iter()
            .any(|known| known.id == found.id && known.path != found.path)
        {
            return Err("This folder is not a copy of a campaign in Splat.".into());
        }
        let copy = crate::content_workspace::PackageCopy::write_campaign(self, &path, &self.name)?;
        let campaign = CampaignDocument::discover(&path)?.ok_or("Campaign.md is missing.")?;
        let id = campaign.id;
        let mut after = self.data.clone();
        let before = after.active_campaign_id.replace(id);
        after.campaigns.push(campaign);
        if let Err(error) = self.persist(after) {
            return Err(copy.roll_back(error));
        }
        let name = self.campaign_label(id).unwrap_or_else(|| self.name.clone());
        self.clear_form();
        self.form_open = false;
        self.added = Some((id, String::new()));
        let copy = std::rc::Rc::new(copy);
        self.copies.insert(id, copy.clone());
        self.acts.done(
            id,
            copy_registered(&name),
            "Undo add campaign",
            move |page| {
                let data = page.undo_copy_files(&copy, id, before)?;
                page.saved(data);
                Ok(())
            },
        );
        self.error = None;
        Ok(())
    }

    pub fn campaign_label(&self, id: Uuid) -> Option<String> {
        self.labeled_campaigns()
            .find(|(c, _)| c.id == id)
            .map(|(_, label)| label)
    }

    pub fn all(&self) -> &[Campaign] {
        &self.data.campaigns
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

    pub fn modules(&self) -> &[crate::persistence::Module] {
        &self.data.modules
    }

    pub fn module_positions(&self) -> &Revised<HashMap<Uuid, usize>> {
        &self.module_positions
    }

    fn replace_data(&mut self, data: UserData) {
        self.switch_error = None;
        if self.data.active_campaign_id != data.active_campaign_id {
            self.links.clear();
            if let Some((_, words)) = &mut self.added {
                *words = "Current campaign.".into();
            }
        }
        let old = self.data.by_id();
        let new = data.by_id();
        for id in old.keys().chain(new.keys()) {
            if old.get(id) != new.get(id) {
                self.acts.changed(id);
                self.copies.remove(id);
                if old
                    .get(id)
                    .zip(new.get(id))
                    .is_none_or(|(a, b)| a.name != b.name || a.path != b.path)
                {
                    self.details.changed(id);
                }
                if !new.contains_key(id)
                    && self.added.as_ref().is_some_and(|(owner, _)| owner == id)
                {
                    self.added = None;
                }
            }
        }
        if let Some(id) = self.editing()
            && !new.contains_key(&id)
        {
            self.hold_form();
            self.clear_form();
        }
        if self.data.modules != data.modules {
            self.module_positions = index_modules(&data.modules);
        }
        self.data = data;
    }

    pub fn active_id(&self) -> Option<Uuid> {
        self.data.active_campaign_id.filter(|_| self.writable)
    }

    pub fn registered_module(&self, id: Uuid) -> Option<&crate::persistence::Module> {
        self.data.modules.get(*self.module_positions.get(&id)?)
    }

    pub fn unregistered_modules(&self) -> &[crate::persistence::Module] {
        &self.data.unregistered_modules
    }

    pub fn unregistered_module(&self, id: Uuid) -> Option<&crate::persistence::Module> {
        self.data
            .unregistered_modules
            .iter()
            .find(|module| module.id == id)
    }

    pub fn set_selection_draft(&mut self, owner: Option<Uuid>) {
        self.selection_draft = owner;
    }

    pub fn selection_block(&self) -> Option<&'static str> {
        self.active_id().and_then(|id| self.selection_block_for(id))
    }

    fn selection_block_for(&self, owner: Uuid) -> Option<&'static str> {
        self.selection_draft
            .filter(|id| *id == owner)
            .map(|_| "Save or discard your changes in Campaign → Packages first.")
    }

    pub(crate) fn check_choice(&self) -> Result<(), String> {
        self.selection_block()
            .map_or(Ok(()), |reason| Err(reason.to_owned()))
    }

    pub fn register_module(&mut self, module: crate::persistence::Module) -> Result<(), String> {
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

    fn module_namespace(module: &crate::persistence::Module) -> Option<String> {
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

    pub(crate) fn check_package(
        &self,
        path: &std::path::Path,
        namespace: Option<&str>,
    ) -> Result<(), String> {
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
        module: crate::persistence::Module,
        expected: Option<&crate::persistence::Module>,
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
    #[cfg(any(test, feature = "test-support"))]
    pub fn at(path: PathBuf) -> Self {
        let mut campaigns = Self::from_data(Some(Store::at(path)), UserData::default(), false);
        campaigns.reload();
        campaigns
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_for_test(&mut self, campaign: &Campaign) {
        let mut data = self.data.clone();
        if !data.campaigns.iter().any(|known| known.id == campaign.id) {
            data.campaigns.push(campaign.clone());
        }
        data.active_campaign_id = Some(campaign.id);
        self.persist(data).unwrap();
    }

    pub fn unregister_module(&mut self, module: &crate::persistence::Module) -> Result<(), String> {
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
                if let Some(reason) = self.selection_block_for(campaign.id) {
                    return Err(reason.into());
                }
                document.save()?;
            }
        }
        let mut data = self.data.clone();
        data.unregistered_modules.retain(|known| known.id != id);
        data.unregistered_modules.push(module.clone());
        data.modules.retain(|m| m.id != id);
        self.persist(data)
    }

    fn reload(&mut self) {
        self.form_error = None;
        self.folder = Folder::Unchecked;
        let Some(store) = &mut self.store else {
            return;
        };
        let loaded = store.load().and_then(|mut data| {
            self.manifest_errors.clear();
            for campaign in &mut data.campaigns {
                self.read_registration(campaign);
            }
            data.validate()?;
            Ok(data)
        });
        let data = match loaded {
            Ok(data) => data,
            Err(error) => {
                self.list_result(Some(error));
                self.writable = false;
                return;
            }
        };
        if let Some(id) = self.editing()
            && let Some(saved) = data.campaigns.iter().find(|c| c.id == id)
        {
            self.start_edit(saved, false);
        }
        self.replace_data(data);
        self.end_superseded();
        self.show_manifest_errors();
        self.writable = true;
    }

    fn read_registration(&mut self, campaign: &mut Campaign) {
        match CampaignDocument::load(campaign) {
            Ok(document) => {
                *campaign = document.campaign;
                self.manifest_errors.remove(&campaign.id);
                self.held_manifests
                    .get_mut()
                    .insert(campaign.id, (document.path, document.text));
            }
            Err(error) => {
                self.manifest_errors
                    .insert(campaign.id, format!("{}: {error}", campaign.path.display()));
                *campaign = crate::persistence::registration(campaign.id, campaign.path.clone());
            }
        }
    }

    fn show_manifest_errors(&mut self) {
        let error = (!self.manifest_errors.is_empty()).then(|| {
            self.manifest_errors
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        });
        self.list_result(error);
    }

    fn persist(&mut self, data: UserData) -> Result<(), String> {
        self.check_settings(&data)?;
        let existing = self.data.by_id();
        let mut changes = Vec::new();
        for campaign in &data.campaigns {
            let previous = existing.get(&campaign.id).copied();
            if previous != Some(campaign) {
                if let Some(reason) = self.selection_block_for(campaign.id) {
                    return Err(reason.into());
                }
                let change = CampaignDocument::metadata_change(campaign, previous)?;
                if change.before != change.after {
                    changes.push(change);
                }
            }
        }
        if self.data.same_settings(&data) {
            crate::file_batch::apply(&changes).done()?;
        } else {
            self.store
                .as_mut()
                .ok_or("Settings are unavailable.")?
                .save_with(&data, changes)?;
        }
        self.saved(data);
        Ok(())
    }

    fn saved(&mut self, data: UserData) {
        self.replace_data(data);
        self.hold_manifests();
        self.list_result(None);
    }

    fn hold_manifests(&mut self) {
        for campaign in &self.data.campaigns {
            if let Ok(document) = CampaignDocument::load(campaign) {
                self.manifest_errors.remove(&campaign.id);
                self.held_manifests
                    .get_mut()
                    .insert(campaign.id, (document.path, document.text));
            }
        }
    }

    pub fn remember_campaign_document(&self, document: &CampaignDocument) {
        self.held_manifests.borrow_mut().insert(
            document.campaign.id,
            (document.path.clone(), document.text.clone()),
        );
    }

    pub fn campaign_write_preview(&self, campaign: &Campaign) -> (String, &'static str) {
        if let Some((path, text)) = self.held_manifests.borrow().get(&campaign.id)
            && let Ok(entry) = splat::content::Entry::parse(path, text)
        {
            let packages = entry
                .fields
                .get("splat_packages")
                .and_then(serde_yaml_ng::Value::as_sequence)
                .map_or(0, Vec::len);
            let rules = entry
                .fields
                .get("splat_rule_choices")
                .and_then(serde_yaml_ng::Value::as_mapping)
                .map_or(0, serde_yaml_ng::Mapping::len);
            let counts = [
                design::count(packages, "package", "packages"),
                design::count(rules, "rule", "rules"),
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
            (
                format!(
                    "Campaign.md is missing. Splat still has the copy it last read: {}.",
                    if counts.is_empty() {
                        "no package or rule selections"
                    } else {
                        &counts
                    }
                ),
                "Write Campaign.md again",
            )
        } else {
            (NO_CAMPAIGN_COPY.into(), "Write a new Campaign.md")
        }
    }

    fn check_manifest_target(&self, campaign: &Campaign) -> Result<(), String> {
        if self.active_campaign().as_ref() != Some(campaign) {
            return Err("The campaign changed. Check the folder again.".into());
        }
        self.check_settings(&self.data)
    }

    fn refresh_manifest(&mut self, id: Uuid) {
        let mut data = self.data.clone();
        let Some(campaign) = data.campaigns.iter_mut().find(|c| c.id == id) else {
            return;
        };
        self.read_registration(campaign);
        if self.editing() == Some(id) {
            self.start_edit(campaign, false);
        }
        self.replace_data(data);
        self.show_manifest_errors();
    }

    pub fn write_campaign_again(
        &mut self,
        campaign: &Campaign,
    ) -> Result<crate::content_workspace::ManifestWrite, String> {
        self.check_manifest_target(campaign)?;
        if CampaignDocument::discover(&campaign.path)?.is_some() {
            return Err("The campaign already has a manifest. Reload before writing.".into());
        }
        let (path, text) = match self.held_manifests.get_mut().get(&campaign.id) {
            Some(held) => held.clone(),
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
        let write =
            crate::content_workspace::ManifestWrite::restore_campaign(campaign, &path, &text)?;
        self.refresh_manifest(campaign.id);
        Ok(write)
    }

    pub fn undo_campaign_write(
        &mut self,
        campaign: &Campaign,
        write: &crate::content_workspace::ManifestWrite,
    ) -> Result<(), String> {
        self.check_manifest_target(campaign)?;
        if !write.in_folder(&campaign.path) {
            return Err("The campaign folder changed. Reload before undoing.".into());
        }
        write.undo()?;
        self.refresh_manifest(campaign.id);
        Ok(())
    }

    pub fn link(&mut self, remote_id: Option<String>) -> Result<(), String> {
        let id = self
            .data
            .active_campaign_id
            .ok_or("Select a local campaign.")?;
        let mut data = self.data.clone();
        let campaign = data
            .campaigns
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or("Campaign not found.")?;
        if campaign.dndbeyond_campaign_id != remote_id {
            campaign.dndbeyond_campaign_name = None;
        }
        campaign.dndbeyond_campaign_id = remote_id;
        self.persist(data)
    }

    pub fn put_link_back(
        &mut self,
        id: Uuid,
        saved: Option<&str>,
        before: Option<String>,
        before_name: Option<String>,
    ) -> Result<(), String> {
        let mut data = self.data.clone();
        let campaign = data
            .campaigns
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or("That campaign is no longer in Splat.")?;
        if campaign.dndbeyond_campaign_id.as_deref() != saved {
            return Err(format!(
                "The link of {} changed since, so Undo left it.",
                campaign.name
            ));
        }
        campaign.dndbeyond_campaign_id = before;
        campaign.dndbeyond_campaign_name = before_name;
        self.persist(data)
    }

    pub fn cache_remote_name(
        &mut self,
        id: Uuid,
        remote_id: &str,
        name: &str,
    ) -> Result<(), String> {
        let mut data = self.data.clone();
        let Some(campaign) = data
            .campaigns
            .iter_mut()
            .find(|c| c.id == id && c.dndbeyond_campaign_id.as_deref() == Some(remote_id))
        else {
            return Ok(());
        };
        if self.selection_block_for(id).is_some()
            || campaign.dndbeyond_campaign_name.as_deref() == Some(name)
        {
            return Ok(());
        }
        campaign.dndbeyond_campaign_name = Some(name.into());
        self.persist(data)
    }

    pub fn linked_campaign(&self, remote_id: &str) -> Option<&Campaign> {
        self.all().iter().find(|c| links_to(c, remote_id))
    }

    pub fn linked_labels(&self) -> HashMap<u64, (Uuid, String)> {
        self.labeled_campaigns()
            .filter_map(|(campaign, label)| {
                let remote = campaign.dndbeyond_campaign_id.as_deref()?.parse().ok()?;
                Some((remote, (campaign.id, label)))
            })
            .collect()
    }

    fn clear_form(&mut self) {
        self.end_copy_offer();
        self.form_error = None;
        if matches!(self.owner, FormOwner::Local) {
            self.cleared = None;
        }
        self.owner = FormOwner::Local;
        self.name = std::mem::take(&mut self.add_name);
        self.path = std::mem::take(&mut self.add_path);
        self.folder = Folder::Unchecked;
        self.suggested_path = std::mem::take(&mut self.add_suggested);
    }

    pub fn active_campaign(&self) -> Option<Campaign> {
        let id = self.active_id()?;
        self.data.campaigns.iter().find(|c| c.id == id).cloned()
    }

    pub fn switcher_label(&self) -> &str {
        let current = self.data.active_campaign_id;
        self.data
            .campaigns
            .iter()
            .find(|p| Some(p.id) == current)
            .map(|p| p.name.as_str())
            .unwrap_or(if self.data.campaigns.is_empty() {
                "No campaign"
            } else {
                "Open a campaign"
            })
    }

    pub fn switcher_lock<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        if self.writable {
            blocked
        } else {
            Some("Reload valid campaign settings in Settings first.")
        }
    }

    pub fn choose(&mut self, id: Option<Uuid>) {
        self.select(id);
    }

    pub fn switch_error(&self) -> Option<&str> {
        self.switch_error.as_deref()
    }

    fn select(&mut self, id: Option<Uuid>) {
        let mut data = self.data.clone();
        data.active_campaign_id = id;
        if let Err(error) = self.persist(data) {
            let tried = id.and_then(|id| self.campaign_label(id)).map_or_else(
                || "Could not close the campaign.".to_owned(),
                |name| format!("Could not open “{name}”."),
            );
            let kept = self
                .active_id()
                .and_then(|id| self.campaign_label(id))
                .map_or_else(
                    || "No campaign is open.".to_owned(),
                    |name| format!("“{name}” is still open."),
                );
            self.switch_error = Some(format!("{tried} {kept} {error}"));
        }
    }

    pub fn link_lock(blocked: Option<&str>) -> Option<&str> {
        blocked.map(|reason| match reason {
            PAUSE_TO_SWITCH => {
                "Pause the fight to change the folder, the session folder or the link."
            }
            CLOSE_TO_SWITCH => {
                "Close the fight to change the folder, the session folder or the link."
            }
            _ => reason,
        })
    }

    pub fn end_superseded(&mut self) {
        self.copies.retain(|id, copy| {
            if copy.superseded() || !copy.on_disk() {
                self.acts.changed(id);
                return false;
            }
            self.acts.of(id).is_some()
        });
    }

    fn register_again(&mut self, removal: &Removal) -> Result<UserData, String> {
        let campaign = &removal.campaign;
        if self
            .data
            .campaigns
            .iter()
            .any(|known| known.id == campaign.id || known.path == campaign.path)
        {
            return Err(format!("{} is in Splat again.", campaign.name));
        }
        if !campaign.path.is_dir() {
            return Err(format!(
                "The folder of {} is gone, so Undo cannot put it back. Add the campaign again from its new folder.",
                campaign.name
            ));
        }
        let restored = CampaignDocument::load(campaign)
            .map_err(|error| format!("Undo cannot put {} back: {error}", campaign.name))?;
        self.require_writable()?;
        let mut data = self.data.clone();
        data.campaigns
            .insert(removal.at.min(data.campaigns.len()), restored.campaign);
        if removal
            .opened
            .is_some_and(|opened| opened == data.active_campaign_id)
        {
            data.active_campaign_id = Some(campaign.id);
        }
        let store = self.store.as_mut().ok_or("Settings are unavailable.")?;
        if store.baseline() == Some(removal.written.as_slice()) {
            data.validate()?;
            store.put_back(&removal.written, &removal.before)?;
        } else {
            store.save_with(&data, Vec::new())?;
        }
        Ok(data)
    }

    fn undo_copy_files(
        &mut self,
        copy: &crate::content_workspace::PackageCopy,
        id: Uuid,
        active: Option<Uuid>,
    ) -> Result<UserData, String> {
        let mut data = self.data.clone();
        data.campaigns.retain(|campaign| campaign.id != id);
        if data.active_campaign_id == Some(id) {
            data.active_campaign_id =
                active.filter(|active| data.campaigns.iter().any(|c| c.id == *active));
        }
        self.require_writable()?;
        let store = self.store.as_mut().ok_or("Settings are unavailable.")?;
        store.check_save(&data)?;
        copy.undo()?;
        store.save_with(&data, Vec::new())?;
        Ok(data)
    }

    pub fn import_available(&self, account: &crate::dndbeyond::DndBeyond) -> bool {
        self.import_id().is_none_or(|id| {
            account.remotes().any(|remote| remote.id == id) && self.linked_campaign(id).is_none()
        })
    }

    pub fn import_id(&self) -> Option<&str> {
        match &self.owner {
            FormOwner::Import { id, .. } => Some(id),
            _ => None,
        }
    }

    pub fn importing(&self, remote: &str) -> bool {
        self.import_id() == Some(remote)
    }

    pub fn focus_add(&mut self) {
        if !matches!(self.owner, FormOwner::Local) {
            self.hold_form();
            self.clear_form();
        }
        self.form_open = true;
        self.focus_name = true;
    }

    pub fn form_open(&self) -> bool {
        self.editing().is_some() || self.form_open
    }

    fn details_edits(&self) -> Option<(Option<&str>, Option<&str>)> {
        let id = self.editing()?;
        let saved = self.data.campaigns.iter().find(|c| c.id == id)?;
        let name = (self.name.trim() != saved.name).then_some(self.name.as_str());
        let path =
            (std::path::Path::new(self.path.trim()) != saved.path).then_some(self.path.as_str());
        (name.is_some() || path.is_some()).then_some((name, path))
    }

    fn details_unchanged(&self) -> bool {
        self.editing().is_some() && self.details_edits().is_none()
    }

    fn form_reason(&self, unchanged: bool) -> Option<&'static str> {
        if !self.path.trim().is_empty() && !std::path::Path::new(self.path.trim()).is_absolute() {
            return Some("Enter the full folder path or choose a folder.");
        }
        if self.editing().is_none() {
            match self.add_action() {
                AddAction::Checking => return Some("Wait for the folder check."),
                AddAction::Check | AddAction::Open | AddAction::Link => return None,
                AddAction::Add => {}
            }
        }
        match (self.name.trim().is_empty(), self.path.trim().is_empty()) {
            (true, true) if self.all().is_empty() && !self.import_open() => {
                Some("Type a name to start a campaign, or browse to open one.")
            }
            (true, true) => Some("Enter a campaign name and a folder first."),
            (true, false) => Some("Enter a campaign name first."),
            (false, true) => Some("Choose a folder first."),
            (false, false) if unchanged => Some("No changes to save."),
            (false, false) => None,
        }
    }
}
pub const CLOSE_TO_SWITCH: &str = "Close the fight to change campaigns.";
pub const PAUSE_TO_SWITCH: &str = "Pause the fight to change campaigns.";
pub const FOLDER_HELP: &str = "Notes, encounters and runs go here. An Obsidian vault folder works.";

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
const OTHER_LINK: &str = "This folder is linked to another D&D Beyond campaign.";

fn discover_folder(path: &std::path::Path) -> Result<Option<Campaign>, String> {
    let root = path
        .canonicalize()
        .map_err(splat_content::file_fault::on_read(path))?;
    if root.parent().is_none() || !root.is_dir() {
        return Err("Choose a campaign folder inside a drive.".into());
    }
    CampaignDocument::discover(&root)
}

fn folder_preview(path: &str) -> Option<String> {
    let path = std::path::Path::new(path.trim());
    (path.is_absolute() && path.file_name().is_some() && !path.exists())
        .then(|| path.display().to_string())
}

fn make_folder(path: &str, data: &UserData) -> Result<(), String> {
    let path = std::path::Path::new(path);
    if !path.is_absolute() {
        return Err("Enter the full folder path or choose a folder.".into());
    }
    if path.exists() {
        return Ok(());
    }
    data.check_folders(Some((path, FolderKind::Campaign)))?;
    std::fs::create_dir_all(path).map_err(splat_content::file_fault::on_make_folder(path))
}

pub fn copy_registered(name: &str) -> String {
    format!(
        "Added “{name}” as a new campaign (a copy of a folder Splat knows). Its D&D Beyond link is off."
    )
}
#[path = "campaigns/view.rs"]
mod view;
#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    impl Campaigns {
        fn add_folder(&mut self, name: &str, path: &std::path::Path) {
            self.name = name.into();
            self.path = path.to_string_lossy().into_owned();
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
        campaigns.reload();
        assert_eq!(campaigns.all().len(), 2);
        assert_eq!(campaigns.active_campaign(), Some(healthy.clone()));
        assert!(format!("{:?}", campaigns.error).contains("Campaign.md"));
        std::fs::write(&path, &valid).unwrap();
        std::fs::write(path.with_file_name("Campaign copy.md"), &valid).unwrap();
        let reopened = Campaigns::at(settings);
        assert_eq!(reopened.active_campaign(), Some(healthy));
        assert!(format!("{:?}", reopened.error).contains("Campaign copy.md"));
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
        campaigns.reload();
        let text = format!("{text}\nLatest words read by the Campaign page.\n");
        std::fs::write(&path, &text).unwrap();
        campaigns.remember_campaign_document(&CampaignDocument::load(&campaign).unwrap());
        std::fs::remove_file(&path).unwrap();
        campaigns.reload();
        assert!(!path.exists(), "Reload must never recreate the manifest");
        assert!(CampaignDocument::load(&campaign).is_err());
        assert!(format!("{:?}", campaigns.error).contains("Campaign.md is missing"));
        let (preview, action) = campaigns.campaign_write_preview(&campaign);
        assert!(preview.contains("Splat still has the copy it last read: 1 package."));
        assert_eq!(action, "Write Campaign.md again");
        let fresh = Campaigns::at(temp.path().join("new-settings.json"));
        assert_eq!(
            fresh.campaign_write_preview(&campaign),
            (NO_CAMPAIGN_COPY.into(), "Write a new Campaign.md")
        );
        let missing = campaigns.active_campaign().unwrap();
        assert_eq!(missing.dndbeyond_campaign_id, None);
        assert!(
            campaigns.write_campaign_again(&campaign).is_err(),
            "an old press"
        );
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
        assert!(
            campaigns.details_pending(),
            "held edits still light the rail"
        );
        for campaign in &owners {
            assert_eq!(campaigns.details_action(campaign.id), "Resume details");
            campaigns.start_edit(campaign, false);
            assert_eq!(campaigns.name, format!("{} draft", campaign.name));
            campaigns.set_form_path(&dir.path().to_string_lossy());
            campaigns.commit_form();
            assert!(campaigns.error().is_some(), "a missing manifest stops Save");
            campaigns.cancel_form();
            assert!(
                campaigns.error().is_none(),
                "the next form owns its own error"
            );
        }
    }
    #[test]
    fn unregistering_keeps_package_names_and_finding_a_folder_restores_one_registration() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("campaign");
        std::fs::create_dir(&folder).unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.begin_import("12", "Campaign");
        campaigns.path = folder.to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
        let campaign = campaigns.active_campaign().unwrap();
        let package = crate::persistence::Module {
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
        assert!(
            campaigns.restore_module(package.clone(), None).is_err(),
            "an old restore must not replace a newer registration"
        );
        assert!(
            campaigns.unregister_module(&package).is_err(),
            "an old removal must not take a newer registration"
        );
        let mut overlapping = package;
        overlapping.path = folder;
        assert!(campaigns.restore_module(overlapping, Some(&moved)).is_err());
        assert_eq!(campaigns.modules()[0].path, temp.path().join("new-folder"));
    }
}
