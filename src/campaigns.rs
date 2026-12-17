use crate::design::CreateReasons as _;
use crate::{
    content_workspace::CampaignDocument,
    design::{self, memo::Revised},
    persistence::{Campaign, FolderKind, Store, UserData},
};
use std::{collections::HashMap, path::PathBuf, sync::mpsc};
use uuid::Uuid;

/// What a press in the campaign messages of a footer asks for (`Campaigns::footer_messages`,
/// done by `Campaigns::footer_act`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CampaignAct {
    UndoDiscard,
    UndoRegister,
    UndoRemove,
    /// `Undo link campaign` (D&D Beyond's link result: `DndBeyond::undo_link`).
    UndoLink,
    BuildEncounter(Uuid),
    Session(Uuid),
    RegisterAsNew(CopyTicket),
}

/// The kept results of the campaign form and list (migration-32 C0): the store issues each
/// result's order when its act is done, so the footer puts them newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormResult {
    /// Discard belongs to the details it replaced, even while another form is open.
    Discarded(Uuid),
    /// Each copy keeps its own inverse until its files or registration change.
    Added(Uuid),
    /// This campaign, just removed from Splat: its Undo registers it again at its place. Each
    /// removed campaign keeps its own result; it ends with its Undo, or when the campaign is in
    /// Splat again.
    Removed(Uuid),
}

crate::design::results::result_scope!(FormResult, ());

#[derive(Default)]
struct FormRows {
    added: Vec<design::results::Position>,
    discarded: HashMap<Uuid, design::results::Position>,
    removed: Vec<design::results::Position>,
}

/// What a kept result's act left: the dropped draft, or the add's words.
enum FormKept {
    Discarded {
        campaign: Uuid,
        name: String,
        path: String,
    },
    Added {
        id: Uuid,
        words: String,
    },
    /// A copied campaign's registration, with what `Undo add campaign` takes back: the
    /// copy's own file changes, its campaign ID, and the active campaign before it. The Undo's
    /// data lives in its result, so it ends with it and never acts for another result.
    CopyRegistered {
        words: String,
        // A later write can end the inverse without undoing the registration.
        copy: Option<crate::content_workspace::PackageCopy>,
        id: Uuid,
        before: Option<Uuid>,
    },
    /// What `Remove from Splat` took.
    Removed(Removal),
}

enum FormEvent {
    Switched,
    Written,
    Reload,
    Details(HashMap<Uuid, String>),
}

impl design::results::Reconcile for FormKept {
    type With = FormEvent;

    fn reconcile(&mut self, event: &FormEvent) {
        match (self, event) {
            (Self::Added { words, .. }, FormEvent::Switched) => *words = "Current campaign.".into(),
            (Self::Removed(removal), FormEvent::Switched) => removal.opened_label = None,
            (Self::CopyRegistered { copy, .. }, FormEvent::Written) => {
                copy.take_if(|copy| copy.superseded());
            }
            (Self::CopyRegistered { copy, .. }, FormEvent::Reload) => {
                copy.take_if(|copy| !copy.on_disk());
            }
            (
                Self::CopyRegistered {
                    copy, words, id, ..
                },
                FormEvent::Details(changes),
            ) => {
                if let Some(name) = changes.get(id) {
                    *words = format!("Added “{name}” as a new campaign.");
                    *copy = None;
                }
            }
            _ => {}
        }
    }
}

/// What `Remove from Splat` took: the registration, its place in the list, the campaign it
/// opened in its place (when the removed one was open), and the settings file's bytes before
/// and after the removal, so an Undo with no change since puts back the exact bytes.
struct Removal {
    campaign: Campaign,
    label: String,
    opened_label: Option<String>,
    at: usize,
    opened: Option<Option<Uuid>>,
    before: Vec<u8>,
    written: Vec<u8>,
}

impl crate::design::results::Kept for FormKept {
    type Owner = FormResult;
    // The form ends its own result at each end event above (`end_result`).
    // Undo discard and Undo add campaign leave the store only when they work.
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> FormResult {
        match self {
            Self::Discarded { campaign, .. } => FormResult::Discarded(*campaign),
            Self::Added { id, .. } | Self::CopyRegistered { id, .. } => FormResult::Added(*id),
            Self::Removed(removal) => FormResult::Removed(removal.campaign.id),
        }
    }
}

/// A failed act of the Settings and Link and folder footers (a campaign's, the account's, D&D
/// Beyond's), in its own words: the check's or the system's.
pub struct NotDone(
    crate::design::outcome::Sentence,
    crate::design::outcome::Severity,
);

impl NotDone {
    /// A failed act: the error tone.
    pub fn words(words: &str) -> Self {
        Self(
            footer_words(words),
            crate::design::outcome::Severity::NotSaved,
        )
    }

    /// An act that waits for the DM to fix something first (a copy that needs an entry of
    /// this campaign only): the warning tone.
    pub fn needs_fixing(words: &str) -> Self {
        Self(
            footer_words(words),
            crate::design::outcome::Severity::NeedsFixing,
        )
    }
}

impl crate::design::outcome::Fault for NotDone {
    fn severity(&self) -> crate::design::outcome::Severity {
        self.1
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        self.0.clone()
    }
}

/// Words of the Settings and Link and folder footers made from data (a result that names a
/// campaign, a check's or the system's error) as a sentence: the one escape of these footers.
#[allow(
    clippy::disallowed_methods,
    reason = "the footer’s results and errors are made from data, or come from the system"
)]
pub fn footer_words(words: &str) -> crate::design::outcome::Sentence {
    crate::design::outcome::Sentence::outside(words).unwrap_or(crate::sentence!("It did not work."))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static MODULE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A details draft overrides only the name or folder the DM changed.
type DetailEdits = (Option<String>, Option<String>);

/// The remote name follows the original two fields so older drafts remain readable.
#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct ImportDraft(pub String, pub String, #[serde(default)] pub String);

/// Exactly one form owns the name and folder fields.
enum FormOwner {
    Local,
    Details(Uuid),
    Import { id: String, name: String },
}

/// The folder the Add form showed. Only a failed Open can offer a copy.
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

/// Enter and the button must act on the choice shown when pressed.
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

/// A press belongs to one offer, even if the same folder is offered again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyTicket(design::memo::Revision);

pub struct Campaigns {
    draft_editor: splat_content::recovery::Editor,
    store: Option<Store>,
    data: UserData,
    /// Positions in registration order. A new catalogue gets a new revision, including on rename.
    module_positions: Revised<HashMap<Uuid, usize>>,
    error: Option<String>,
    form_error: Option<String>,
    /// A failed switch belongs to the selector until settings are reloaded or saved.
    switch_error: Option<String>,
    manifest_errors: std::collections::BTreeMap<Uuid, String>,
    /// Published by the Packages page for actions that would replace its draft's baseline.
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
    /// The discarded details draft and the add's result, each with the order its act took.
    results: crate::design::Results<FormResult, FormKept>,
    rows: design::results::FooterIndex<Option<Uuid>, FormRows>,
    /// Import forms waiting for their remote row or for the shared fields to be free.
    imports: std::collections::BTreeMap<String, Revised<ImportDraft>>,
    discarded_imports: HashMap<String, design::memo::Revision>,
    folder: Folder,
    suggested_path: bool,
    /// The DM asked to go on to Encounters, from that message.
    pub wants_encounters: bool,
}

/// Distinguish equal names by the shortest unique folder suffix. Put the
/// suffix first so it stays visible in the rail and narrow menus.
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

/// A missing Campaign.md without a copy. The write is a choice the DM makes with the button.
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
            draft_editor: Default::default(),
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
            results: Default::default(),
            rows: Default::default(),
            imports: Default::default(),
            discarded_imports: Default::default(),
            folder: Folder::New,
            suggested_path: false,
            wants_encounters: false,
        }
    }

    /// Account forms belong to this computer. A details draft can belong to a campaign
    /// other than the open one. Only the fields edited here override its latest values.
    pub fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        account: &crate::dndbeyond::DndBeyond,
    ) {
        if !self.writable {
            return;
        }
        // A pending Add can return after a failed reload while another form owns the fields.
        let adding = matches!(self.owner, FormOwner::Local);
        // Older drafts have only the two strings. Treat their folder as a deliberate choice.
        #[derive(serde::Deserialize)]
        struct AddDraft(String, String, #[serde(default)] bool);
        let (name, path, suggested) = if adding {
            (&mut self.name, &mut self.path, &mut self.suggested_path)
        } else {
            (
                &mut self.add_name,
                &mut self.add_path,
                &mut self.add_suggested,
            )
        };
        let (add, add_work) = drafts.claim::<AddDraft>(
            &self.draft_editor,
            splat_content::recovery::Kind::CAMPAIGN_ADD,
        );
        if let Some(AddDraft(saved_name, saved_path, live)) = add_work
            && name.is_empty()
            && path.is_empty()
            && !self.data.campaigns.iter().any(|c| {
                c.path == std::path::Path::new(saved_path.trim()) && c.name == saved_name.trim()
            })
        {
            *name = saved_name;
            *path = saved_path;
            self.focus_name |= adding;
            *suggested = live;
            if adding {
                self.folder = Folder::Unchecked;
            }
        }
        add.changes(drafts, !name.is_empty() || !path.is_empty(), || {
            (name, path, suggested)
        });
        self.recover_details(drafts);

        // Wait for the matching remote row. A restart never connects an account or adds a
        // campaign. A local Add typed while the list was loading stays behind the import.
        let (import, import_work) = drafts
            .claim::<std::collections::BTreeMap<String, ImportDraft>>(
                &self.draft_editor,
                splat_content::recovery::Kind::CAMPAIGN_IMPORT,
            );
        if let Some(imports) = import_work {
            for (id, fields) in imports {
                if !self.importing(&id) {
                    self.imports
                        .entry(id)
                        .or_insert_with(|| Revised::new(fields));
                }
            }
        }
        if matches!(self.owner, FormOwner::Local)
            && !self.imports.is_empty()
            && !self.form_open
            && let Some(remote) = account.remotes().find(|entry| {
                self.imports.contains_key(entry.id) && self.linked_campaign(entry.id).is_none()
            })
        {
            self.begin_import(remote.id, remote.name);
        }
        import.changes(
            drafts,
            self.import_open() || !self.imports.is_empty(),
            || {
                let mut imports: std::collections::BTreeMap<_, _> = self
                    .imports
                    .iter()
                    .map(|(id, fields)| (id, (&fields.0, &fields.1, &fields.2)))
                    .collect();
                if let FormOwner::Import { id, name } = &self.owner {
                    imports.insert(id, (&self.name, &self.path, name));
                }
                imports
            },
        );
    }

    fn recover_details(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        use splat_content::recovery::Kind;
        let ids = drafts
            .campaign_details()
            .chain(self.held_details.keys().copied())
            .chain(self.editing())
            .collect::<std::collections::BTreeSet<_>>();
        for id in ids {
            let (details, saved) =
                drafts.claim::<DetailEdits>(&self.draft_editor, Kind::details(id));
            if let Some(fields) = saved
                && self.editing() != Some(id)
            {
                self.held_details.entry(id).or_insert(fields);
                if matches!(self.owner, FormOwner::Local)
                    && let Some(saved) = self.data.campaigns.iter().find(|c| c.id == id).cloned()
                {
                    self.start_edit(&saved, false);
                }
            }
            if self.editing() == Some(id) {
                let edits = self.details_edits();
                details.changes(drafts, edits.is_some(), || edits);
            } else {
                let held = self.held_details.get(&id);
                details.changes(drafts, held.is_some(), || held);
            }
        }
    }

    /// Keep the current form's edits before another form takes the name and folder fields.
    fn hold_form(&mut self) {
        self.end_copy_offer();
        self.form_error = None;
        self.folder = Folder::New;
        let suggested = std::mem::take(&mut self.suggested_path);
        match &self.owner {
            FormOwner::Import { id, name } => {
                self.imports.insert(
                    id.clone(),
                    Revised::new(ImportDraft(
                        std::mem::take(&mut self.name),
                        std::mem::take(&mut self.path),
                        name.clone(),
                    )),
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

    /// `Add…` on a remote campaign: the import form opens for it, with a folder Splat proposes
    /// and the name field taking the keyboard.
    pub fn begin_import(&mut self, id: &str, name: &str) {
        self.hold_form();
        self.discarded_imports.remove(id);
        self.owner = FormOwner::Import {
            id: id.into(),
            name: name.into(),
        };
        self.focus_name = true;
        if let Some(words) = self.imports.remove(id) {
            self.name = words.0.clone();
            self.path = words.1.clone();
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
        // Beside the first campaign, else in Documents/Splat.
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

    /// A list action replaces the form's message. Its error cannot inherit a copy action.
    fn list_result(&mut self, error: Option<String>) {
        self.end_copy_offer();
        self.error = error;
    }

    pub fn copy_ticket(&self) -> Option<CopyTicket> {
        match &self.folder {
            Folder::Copy(source) => Some(CopyTicket(source.revision())),
            _ => None,
        }
    }

    /// An Add cannot turn into an Open, or vice versa, while the form is on screen.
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

    /// Return the prior campaign only when this press also wrote a new link to
    /// an existing folder. The account owns that link's result and Undo.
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
            campaign.name = self.name.trim().into();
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
        // An add opens the campaign it adds (its result's `Build an encounter` goes there). A
        // save of details changes the details only: the open campaign stays open.
        if adding {
            data.active_campaign_id = Some(campaign.id);
        }
        self.persist(data)?;
        if linking.is_some() {
            self.clear_form();
            self.form_open = false;
        } else if adding {
            let verb = if reopening { "Opened" } else { "Added" };
            self.finish_add(FormKept::Added {
                id: campaign.id,
                words: format!(
                    "{verb} “{}”.",
                    self.campaign_label(campaign.id).unwrap_or(campaign.name)
                ),
            });
        } else {
            self.clear_form();
        }
        Ok(linking)
    }

    fn finish_add(&mut self, result: FormKept) {
        self.clear_form();
        self.form_open = false;
        // Opening the same copy twice must not spend its Undo.
        if let FormKept::Added { id, .. } = &result
            && self
                .results
                .get(&FormResult::Added(*id))
                .is_some_and(|row| matches!(row.value(), FormKept::CopyRegistered { .. }))
        {
            return;
        }
        // Plain success has no inverse. Keep only the latest one, plus each copy.
        self.results
            .end_unreachable(|entry| !matches!(entry, FormKept::Added { .. }));
        self.results.record(result);
    }

    fn register_campaign_copy(
        &mut self,
        ticket: CopyTicket,
    ) -> Result<(), design::results::ByTicket<String>> {
        if self.copy_ticket() != Some(ticket) {
            return Err(design::results::ByTicket::Gone);
        }
        self.write_campaign_copy()
            .map_err(design::results::ByTicket::Failed)
    }

    pub(crate) fn check_copy_folder(&self, root: &std::path::Path) -> Result<(), String> {
        self.data
            .check_folders(Some((root, FolderKind::Campaign)))?;
        self.check_registration()
    }

    fn check_registration(&self) -> Result<(), String> {
        if !self.writable {
            return Err("Reload valid campaign settings before saving.".into());
        }
        self.store
            .as_ref()
            .ok_or("Settings are unavailable.")?
            .check_save(&self.data)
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
        let before = self.data.clone();
        let mut after = before.clone();
        after.active_campaign_id = Some(campaign.id);
        after.campaigns.push(campaign);
        if let Err(error) = self.persist(after) {
            return Err(copy.roll_back(error));
        }
        let name = self.campaign_label(id).unwrap_or_else(|| self.name.clone());
        let warning = copy.warning().map(str::to_owned);
        self.finish_add(FormKept::CopyRegistered {
            words: copy_registered(&name),
            copy: Some(copy),
            id,
            before: before.active_campaign_id,
        });
        self.error = warning;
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
        #[cfg(any(test, feature = "test-support"))]
        MODULE_READS.with(|reads| reads.set(reads.get() + 1));
        &self.data.modules
    }

    pub fn module_positions(&self) -> &Revised<HashMap<Uuid, usize>> {
        &self.module_positions
    }

    fn replace_data(&mut self, data: UserData) {
        self.switch_error = None;
        if self.data.active_campaign_id != data.active_campaign_id {
            self.results.reconcile(&FormEvent::Switched);
        }
        let old: HashMap<_, _> = self.data.campaigns.iter().map(|c| (c.id, c)).collect();
        let new: HashMap<_, _> = data.campaigns.iter().map(|c| (c.id, c)).collect();
        self.results.end_unreachable(|entry| match entry {
            FormKept::Removed(removal) => !new.contains_key(&removal.campaign.id),
            FormKept::Added { id, .. } => old.get(id) == new.get(id),
            FormKept::Discarded { campaign: id, .. } => old
                .get(id)
                .zip(new.get(id))
                .is_some_and(|(a, b)| a.name == b.name && a.path == b.path),
            FormKept::CopyRegistered { id, .. } => old
                .get(id)
                .zip(new.get(id))
                .is_some_and(|(a, b)| a.path == b.path),
        });
        // A changed copy can still lead to its encounter builder, without the inverse.
        let changed: HashMap<_, _> = data
            .campaigns
            .iter()
            .filter(|c| old.get(&c.id).is_some_and(|prior| *prior != *c))
            .map(|c| (c.id, c.name.clone()))
            .collect();
        if !changed.is_empty() {
            self.results.reconcile(&FormEvent::Details(changed));
        }
        // Remove and Undo register can take the form's owner out of the list.
        if let Some(id) = self.editing()
            && !data.campaigns.iter().any(|c| c.id == id)
        {
            self.hold_form();
            self.clear_form();
        }
        if self.data.modules != data.modules {
            self.module_positions = index_modules(&data.modules);
        }
        self.data = data;
    }

    /// Validated settings always contain the active campaign, when one is selected.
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
        let mut data = self.data.clone();
        data.unregistered_modules
            .retain(|known| known.id != module.id);
        data.modules.push(module);
        self.persist(data)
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

    /// Check a proposed folder before even creating its parents. Resolve links in the
    /// existing part of the path, then append only ordinary folder names.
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
        self.check_registration()
    }

    /// A recovery may replace the folder it saw. A stale choice or Undo cannot
    /// displace a later registration, even one with the same package ID.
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
        let mut store = Store::at(path);
        let data = store.load().unwrap();
        Self::from_data(Some(store), data, true)
    }

    /// Add `campaign` if it is new, and make it the active campaign, as the switcher does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_for_test(&mut self, campaign: &Campaign) {
        let mut data = self.data.clone();
        if !data.campaigns.iter().any(|known| known.id == campaign.id) {
            data.campaigns.push(campaign.clone());
        }
        data.active_campaign_id = Some(campaign.id);
        self.persist(data).unwrap();
    }

    /// The same startup load as `default`, from a temporary settings file.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_at(path: PathBuf) -> Self {
        let mut campaigns = Self::at(path);
        campaigns.reload();
        campaigns
    }

    pub fn unregister_module(&mut self, module: &crate::persistence::Module) -> Result<(), String> {
        let id = module.id;
        if self.registered_module(id) != Some(module) {
            return Err("The package registration changed. Check its folder again.".into());
        }
        // Keep the last registration name in older campaign manifests too.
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
        if let Some(store) = &mut self.store {
            match store.load() {
                Ok(mut data) => {
                    self.manifest_errors.clear();
                    for campaign in &mut data.campaigns {
                        if let Err(error) = CampaignDocument::reload_metadata(campaign) {
                            self.manifest_errors.insert(
                                campaign.id,
                                format!("{}: {error}", campaign.path.display()),
                            );
                        } else if let Ok(document) = CampaignDocument::load(campaign) {
                            self.held_manifests
                                .get_mut()
                                .insert(campaign.id, (document.path, document.text));
                        }
                    }
                    if let Err(error) = data.validate() {
                        self.list_result(Some(error));
                        self.writable = false;
                        return;
                    }
                    // Compare with the old values before taking the new ones from disk.
                    if let Some(id) = self.editing()
                        && let Some(saved) = data.campaigns.iter().find(|c| c.id == id)
                    {
                        self.start_edit(saved, false);
                    }
                    self.replace_data(data);
                    self.results.reconcile(&FormEvent::Reload);
                    let error = (!self.manifest_errors.is_empty()).then(|| {
                        self.manifest_errors
                            .values()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    });
                    self.list_result(error);
                    self.writable = true;
                }
                Err(error) => {
                    self.list_result(Some(error));
                    self.writable = false;
                }
            }
        }
    }

    fn persist(&mut self, data: UserData) -> Result<(), String> {
        if !self.writable {
            return Err("Reload valid campaign settings before saving.".into());
        }
        self.store
            .as_ref()
            .ok_or("Settings are unavailable.")?
            .check_save(&data)?;
        let mut changes = Vec::new();
        for campaign in &data.campaigns {
            let previous = self.data.campaigns.iter().find(|c| c.id == campaign.id);
            if previous != Some(campaign) {
                if let Some(reason) = self.selection_block_for(campaign.id) {
                    return Err(reason.into());
                }
                let change = CampaignDocument::metadata_change(campaign, previous)?;
                // Registration can follow a copy that already wrote all the fields.
                // Rewriting the same manifest would end the copy's own Undo.
                if change.before != change.after {
                    changes.push(change);
                }
            }
        }
        self.store
            .as_mut()
            .ok_or("Settings are unavailable.")?
            .save_with(&data, changes)?;
        self.saved(data);
        Ok(())
    }

    // An Undo must return its results to the form before a campaign change can end any of them.
    fn saved(&mut self, data: UserData) {
        self.replace_data(data);
        self.hold_manifests();
        self.list_result(None);
    }

    /// Each campaign's manifest as read now: the bytes a later write checks against.
    fn hold_manifests(&mut self) {
        for campaign in &self.data.campaigns {
            if let Ok(document) = CampaignDocument::load(campaign) {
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

    /// The whole message for a missing Campaign.md, and the action that writes it.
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

    pub fn write_campaign_again(
        &self,
        campaign: &Campaign,
    ) -> Result<crate::content_workspace::ManifestWrite, String> {
        if let Some((path, text)) = self.held_manifests.borrow().get(&campaign.id) {
            crate::content_workspace::ManifestWrite::restore_campaign(campaign, path, text)
        } else {
            let document = CampaignDocument::new(campaign)?;
            crate::content_workspace::ManifestWrite::restore_campaign(
                campaign,
                &document.path,
                &document.text,
            )
        }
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

    /// Undo of a saved link: this campaign gets `before` back (with its kept remote name) while
    /// its link is still `saved`; otherwise it refuses, with the reason.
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
        // A best-effort name refresh can wait. It shares Campaign.md with
        // the selections the DM is still editing.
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

    /// Match numeric remote IDs and disambiguate repeated names once for the entire list.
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

    /// The campaign switcher's words for a UI that draws it itself (the GPUI rail): the active
    /// campaign's name, else `No campaign` or `Open a campaign`.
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

    /// Why the switcher cannot change now: `blocked` (an open run, a draft), or settings that
    /// could not be read.
    pub fn switcher_lock<'a>(&self, blocked: Option<&'a str>) -> Option<&'a str> {
        if self.writable {
            blocked
        } else {
            Some("Reload valid campaign settings in Settings first.")
        }
    }

    /// Make `id` the active campaign (`None`: no campaign), as the switcher does.
    pub fn choose(&mut self, id: Option<Uuid>) {
        self.select(id);
    }

    pub fn settings_warning(&self) -> Option<&str> {
        self.store
            .as_ref()?
            .warning
            .as_ref()
            .map(|(words, _)| words.as_str())
    }

    pub fn retry_settings_save(&mut self) {
        if let Some(store) = &mut self.store {
            store.retry_save(&self.data);
        }
    }

    pub fn dismiss_settings_warning(&mut self) {
        if let Some(store) = &mut self.store {
            store.warning = None;
        }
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

    /// The Link and folder page's lock, in its own words: a run's lock names what it keeps.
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

    fn form_rows(&self) -> std::sync::Arc<FormRows> {
        self.rows
            .get(self.results.revision(), self.active_id(), || {
                let mut rows = FormRows::default();
                for (at, shown) in self.results.positions(&()) {
                    match shown.value() {
                        FormKept::Discarded { campaign, .. } => {
                            rows.discarded.insert(*campaign, at);
                        }
                        FormKept::Added { id, .. } if self.active_id() != Some(*id) => {}
                        FormKept::Added { .. } | FormKept::CopyRegistered { .. } => {
                            rows.added.push(at)
                        }
                        FormKept::Removed(_) => rows.removed.push(at),
                    }
                }
                rows
            })
    }

    fn added_is_active(&self) -> bool {
        self.active_id()
            .is_some_and(|id| self.results.get(&FormResult::Added(id)).is_some())
    }

    fn build_encounter(&mut self, owner: Uuid) {
        if self.active_id() == Some(owner) && self.added_is_active() {
            self.wants_encounters = true;
            self.results.end_unreachable(
                |entry| !matches!(entry, FormKept::Added { id, .. } if *id == owner),
            );
        }
    }

    #[cfg(test)]
    fn added(&self) -> Option<&str> {
        match self
            .results
            .get(&FormResult::Added(self.active_id()?))?
            .value()
        {
            FormKept::Added { words, .. } | FormKept::CopyRegistered { words, .. } => Some(words),
            FormKept::Discarded { .. } | FormKept::Removed(_) => None,
        }
    }

    pub fn end_superseded(&mut self) {
        self.results.reconcile(&FormEvent::Written);
    }

    /// `Undo add campaign`: the copy's own files go back and its registration goes. Other
    /// settings, including changes made since, stay. The active campaign goes back only while
    /// it is still the copy. The result that the Undo followed ends; a failed Undo keeps it.
    fn undo_campaign_copy(&mut self, ticket: design::results::Ticket) -> Result<(), String> {
        let mut results = std::mem::take(&mut self.results);
        let undone = results.undo_by(ticket, |kept| match kept {
            FormKept::CopyRegistered {
                copy, id, before, ..
            } => match copy {
                Some(copy) => self.undo_copy_files(copy, *id, *before),
                None => Err(crate::content_workspace::UNDO_ENDED_REASON
                    .as_str()
                    .to_owned()),
            },
            FormKept::Added { .. } | FormKept::Discarded { .. } | FormKept::Removed(_) => {
                Err("Nothing to undo.".into())
            }
        });
        self.results = results;
        match undone {
            Ok((_, (data, warning))) => {
                self.saved(data);
                self.error = warning;
                Ok(())
            }
            Err(design::results::ByTicket::Failed(error)) => Err(error),
            Err(design::results::ByTicket::Gone) => Err("Nothing to undo.".into()),
        }
    }

    /// The ticket of the add's or the copy's result line, for tests of its Undo.
    #[cfg(test)]
    fn added_ticket(&self) -> design::results::Ticket {
        self.results
            .at_position(self.form_rows().added[0])
            .expect("an add or copy result")
            .ticket_for_caller_test()
    }

    /// `Undo remove`: only the registration comes back, at its place; no campaign file or
    /// folder is written. While the settings file still holds the bytes the removal wrote, it
    /// gets the bytes from before it back. After Splat's own later saves, only this campaign's
    /// entry goes back in. The campaign comes back open only while the one the removal opened in
    /// its place still is. A settings file changed outside Splat, a folder or `Campaign.md` that
    /// is gone, and a campaign that is in Splat again refuse, with the reason.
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
        if let Err(error) = CampaignDocument::load(campaign) {
            return Err(format!("Undo cannot put {} back: {error}", campaign.name));
        }
        if !self.writable {
            return Err("Reload valid campaign settings before saving.".into());
        }
        let store = self.store.as_mut().ok_or("Settings are unavailable.")?;
        let data = if store.baseline() == Some(removal.written.as_slice()) {
            store.put_back(&removal.written, &removal.before)?
        } else {
            let mut data = self.data.clone();
            data.campaigns
                .insert(removal.at.min(data.campaigns.len()), campaign.clone());
            if removal
                .opened
                .is_some_and(|opened| opened == data.active_campaign_id)
            {
                data.active_campaign_id = Some(campaign.id);
            }
            // The registration only: no campaign file changes.
            store.save_with(&data, Vec::new())?;
            data
        };
        Ok(data)
    }

    fn undo_copy_files(
        &mut self,
        copy: &crate::content_workspace::PackageCopy,
        id: Uuid,
        active: Option<Uuid>,
    ) -> Result<(UserData, Option<String>), String> {
        let mut data = self.data.clone();
        data.campaigns.retain(|campaign| campaign.id != id);
        if data.active_campaign_id == Some(id) {
            data.active_campaign_id =
                active.filter(|active| data.campaigns.iter().any(|c| c.id == *active));
        }
        if !self.writable {
            return Err("Reload valid campaign settings before saving.".into());
        }
        let store = self.store.as_mut().ok_or("Settings are unavailable.")?;
        store.check_save(&data)?;
        let warning = copy.undo()?;
        // Only the registration changes. The other campaigns keep their manifests.
        store.save_with(&data, Vec::new())?;
        Ok((data, warning))
    }

    /// Round 26: the campaign form's and the campaign list's messages, in the footer of the pane
    /// that shows them (Settings, or Campaign → Link and folder), so none of them moves the form
    /// or the rows. Each details form shows its own discard Undo when open. Registered
    /// copies keep their own Undo even when a different campaign opens.
    /// `list` is true in Settings, where the add results belong.
    /// `blocked` is the page's lock (a run, a recording, an unsaved draft): the footer is outside
    /// the list's lock, so an action here that changes the campaigns takes it too.
    /// The lines are typed data (layout PR 2b); a press comes back from the pane, and the host
    /// gives it to `footer_act`. The results are the store's (`results`), each with the order
    /// its act took; `frame` is the pane's.
    #[allow(
        clippy::disallowed_methods,
        reason = "the page’s lock words are app-owned `&str` from `blocked_switch`, made into a sentence here"
    )]
    pub fn footer_messages<'f, A: From<CampaignAct> + 'static>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, A>,
        list: bool,
        blocked: Option<&str>,
        session: &'static str,
    ) {
        use design::outcome::{
            Choice, FaultMessage, KeptOutcome, MessageChoice, Notice, Said, Sentence, UndoStep,
            Verb,
        };
        let locked = self.list_lock(blocked);
        let rows = self.form_rows();
        let form_shown = list || self.editing_active();
        if form_shown
            && let Some(editing) = self.editing()
            && let Some(&at) = rows.discarded.get(&editing)
            && let Some(shown) = self.results.at_position(at)
        {
            messages.kept(shown.outcome(frame, |_| {
                KeptOutcome::Notice(
                    Notice::new(crate::sentence!("Discarded the campaign details draft.")),
                    UndoStep::of(Verb::Discard, "Campaign details")
                        .pressed_as(A::from(CampaignAct::UndoDiscard)),
                )
            }));
        }
        if list {
            let reason = locked.map(|why| {
                Sentence::outside(why).unwrap_or(splat::sentence!(
                    "Save or discard your changes to change campaigns."
                ))
            });
            for shown in self.results.visible(frame, &rows.added) {
                let (id, words, undo) = match shown.value() {
                    FormKept::Added { id, words } => (*id, words, None),
                    FormKept::CopyRegistered {
                        id, words, copy, ..
                    } => {
                        let undo = UndoStep::of(Verb::Add, "campaign")
                            .pressed_as(A::from(CampaignAct::UndoRegister));
                        let undo = if copy.is_none() {
                            undo.blocked(crate::content_workspace::UNDO_ENDED_REASON)
                        } else if let Some(reason) = &reason {
                            undo.blocked(reason.clone())
                        } else {
                            undo
                        };
                        (*id, words, Some(undo))
                    }
                    FormKept::Discarded { .. } | FormKept::Removed(_) => continue,
                };
                let mut result = Said::new(footer_words(words));
                if let Some(undo) = undo {
                    result = result.undo(undo);
                }
                if self.active_id() == Some(id) {
                    result = result
                        .choice(Choice::new(
                            if self.all().len() == 1 && !self.form_open() {
                                MessageChoice::Primary(session)
                            } else {
                                MessageChoice::Choice(session)
                            },
                            A::from(CampaignAct::Session(id)),
                        ))
                        .choice(Choice::new(
                            MessageChoice::Choice("Build an encounter"),
                            A::from(CampaignAct::BuildEncounter(id)),
                        ));
                }
                messages.kept(shown.outcome(frame, |_| result.into()));
            }
            // Each removed campaign's own line. Its Undo can open the campaign again, so it
            // waits for what blocks a switch. Don't reserve a blank line for each result.
            for shown in self.results.visible(frame, &rows.removed) {
                let FormKept::Removed(removal) = shown.value() else {
                    continue;
                };
                let name = removal.label.as_str();
                let opened = removal
                    .opened_label
                    .as_ref()
                    .map_or_else(String::new, |next| format!("\nOpened “{next}”."));
                let reason = reason.clone();
                messages.kept(shown.outcome(frame, |_| {
                    let undo = UndoStep::of(Verb::Remove, name)
                        .pressed_as(A::from(CampaignAct::UndoRemove));
                    Said::new(footer_words(&format!(
                        "Removed “{name}”. Folder kept.{opened}"
                    )))
                    .undo(match reason {
                        Some(reason) => undo.blocked(reason),
                        None => undo,
                    })
                    .into()
                }));
            }
        }
        if let Some(error) = self.switch_error() {
            messages.outcome(FaultMessage::new(&NotDone::words(error)));
        }
        if let Some(error) = &self.error {
            messages.outcome(FaultMessage::new(&NotDone::words(error)));
        }
        if form_shown && let Some(error) = self.folder_error() {
            let mut fault = FaultMessage::new(&NotDone::words(error));
            if let Some(ticket) = self.copy_ticket() {
                let reason = locked
                    .or(self.name.trim().is_empty().then_some("Type a name first."))
                    .and_then(Sentence::outside);
                let choice = Choice::new(
                    MessageChoice::Choice("Add as a new campaign"),
                    A::from(CampaignAct::RegisterAsNew(ticket)),
                );
                fault = fault.choice(match reason {
                    Some(reason) => choice.locked_when(true, reason),
                    None => choice,
                });
            }
            messages.outcome(fault);
        }
    }

    /// What a press in the campaign messages of a footer asks for (`footer_messages`), done
    /// after the pane is drawn.
    /// An Undo names its result by the ticket of the line that was pressed (`Results::undo_by`),
    /// so it never undoes a newer result of the same kind.
    pub fn footer_act(&mut self, press: design::outcome::Press<CampaignAct>) {
        match (press.id, press.ticket) {
            (CampaignAct::UndoDiscard, Some(ticket)) => {
                // Only into its own campaign's open form.
                let editing = self.editing();
                let undone = self.results.undo_by(ticket, |kept| match kept {
                    FormKept::Discarded {
                        campaign,
                        name,
                        path,
                    } if Some(*campaign) == editing => Ok((name.clone(), path.clone())),
                    FormKept::Discarded { .. }
                    | FormKept::Added { .. }
                    | FormKept::CopyRegistered { .. }
                    | FormKept::Removed(_) => Err(()),
                });
                if let Ok((_, (name, path))) = undone {
                    self.name = name;
                    self.path = path;
                }
            }
            (CampaignAct::UndoRegister, Some(ticket)) => {
                if let Err(error) = self.undo_campaign_copy(ticket) {
                    self.list_result(Some(error));
                }
            }
            (CampaignAct::UndoRemove, Some(ticket)) => {
                let mut results = std::mem::take(&mut self.results);
                let undone = results.undo_by(ticket, |kept| match kept {
                    FormKept::Removed(removal) => self.register_again(removal),
                    FormKept::Discarded { .. }
                    | FormKept::Added { .. }
                    | FormKept::CopyRegistered { .. } => Err("Nothing to undo.".into()),
                });
                self.results = results;
                match undone {
                    Ok((_, data)) => self.saved(data),
                    Err(design::results::ByTicket::Failed(error)) => self.list_result(Some(error)),
                    Err(design::results::ByTicket::Gone) => {}
                }
            }
            (
                CampaignAct::UndoDiscard | CampaignAct::UndoRegister | CampaignAct::UndoRemove,
                None,
            ) => {}
            // D&D Beyond's result: its host gives it to `DndBeyond::undo_link`.
            (CampaignAct::UndoLink | CampaignAct::Session(_), _) => {}
            (CampaignAct::BuildEncounter(id), _) => self.build_encounter(id),
            (CampaignAct::RegisterAsNew(ticket), _) => self.register_copy_now(ticket),
        }
    }

    pub fn import_drafts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.imports
            .iter()
            .map(|(id, fields)| {
                // Early drafts have only the local name and folder.
                let name = if fields.2.trim().is_empty() {
                    &fields.0
                } else {
                    &fields.2
                };
                (id.as_str(), name.as_str())
            })
            .chain(match &self.owner {
                FormOwner::Import { id, name } => Some((id.as_str(), name.as_str())),
                _ => None,
            })
    }

    pub fn parked_import(&self, id: &str) -> Option<&Revised<ImportDraft>> {
        self.imports.get(id)
    }

    pub fn discard_import(
        &mut self,
        id: &str,
        seen: design::memo::Revision,
    ) -> Option<Revised<ImportDraft>> {
        if self.imports.get(id)?.revision() != seen || !self.writable {
            return None;
        }
        self.discarded_imports.insert(id.to_owned(), seen);
        self.imports.remove(id)
    }

    pub fn import_discarded(&self, id: &str, seen: design::memo::Revision) -> bool {
        self.discarded_imports.get(id) == Some(&seen)
            && !self.importing(id)
            && !self.imports.contains_key(id)
    }

    pub fn undo_import_discard(&mut self, id: &str, fields: &Revised<ImportDraft>) -> bool {
        if !self.writable || !self.import_discarded(id, fields.revision()) {
            return false;
        }
        self.discarded_imports.remove(id);
        self.imports
            .insert(id.to_owned(), Revised::new((**fields).clone()));
        true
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
        // Recovery must not take the fields back before the DM starts typing.
        self.form_open = true;
        self.focus_name = true;
    }

    pub fn form_open(&self) -> bool {
        self.editing().is_some() || self.form_open
    }

    /// Save, the close guard and recovery all use the same comparison.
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

    /// What the form's Save waits for, if anything.
    fn form_reason(&self, unchanged: bool) -> Option<FormReason> {
        if !self.path.trim().is_empty() && !std::path::Path::new(self.path.trim()).is_absolute() {
            return Some(FormReason::Relative);
        }
        if self.editing().is_none() {
            match self.add_action() {
                AddAction::Checking => return Some(FormReason::Checking),
                AddAction::Check | AddAction::Open | AddAction::Link => return None,
                AddAction::Add => {}
            }
        }
        match (self.name.trim().is_empty(), self.path.trim().is_empty()) {
            (true, true) if self.all().is_empty() && !self.import_open() => {
                Some(FormReason::FirstCampaign)
            }
            (true, true) => Some(FormReason::NameAndFolder),
            (true, false) => Some(FormReason::Name),
            (false, true) => Some(FormReason::Folder),
            (false, false) if unchanged => Some(FormReason::Unchanged),
            (false, false) => None,
        }
    }
}

crate::create_reasons! {
    /// Why the campaign form cannot add or save yet: every reason it can show, so its kept line
    /// keeps room for the tallest.
    enum FormReason {
        FirstCampaign => "Type a name to start a campaign, or browse to open one.",
        NameAndFolder => "Enter a campaign name and a folder first.",
        Name => "Enter a campaign name first.",
        Folder => "Choose a folder first.",
        Relative => "Enter the full folder path or choose a folder.",
        Checking => "Wait for the folder check.",
        Unchanged => "No changes to save.",
    }
}
pub const CLOSE_TO_SWITCH: &str = "Close the fight to change campaigns.";
pub const PAUSE_TO_SWITCH: &str = "Pause the fight to change campaigns.";
pub const FOLDER_HELP: &str = "Notes, encounters and runs go here. An Obsidian vault folder works.";

/// By number, because a link can be stored with other formatting. An ID that is not a number
/// links to nothing, and neither does a campaign with no link.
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

/// The folder `Add campaign` will make, whole, after the words `Will create `: only while the
/// folder does not exist yet and its path is whole (`make_folder` makes exactly that one).
fn folder_preview(path: &str) -> Option<String> {
    let path = std::path::Path::new(path.trim());
    (path.is_absolute() && path.file_name().is_some() && !path.exists())
        .then(|| path.display().to_string())
}

/// An add's folder: only a whole path, existing or not (a relative one would mean wherever
/// Splat was started, so every relative path is refused). An existing folder is used as it
/// is; a missing one is made.
fn make_folder(path: &str, data: &UserData) -> Result<(), String> {
    let path = std::path::Path::new(path);
    if !path.is_absolute() {
        return Err(FormReason::Relative.words().into());
    }
    if path.exists() {
        return Ok(());
    }
    data.check_folders(Some((path, FolderKind::Campaign)))?;
    std::fs::create_dir_all(path).map_err(splat_content::file_fault::on_make_folder(path))
}

/// The result of registering a copied campaign folder, named for the new campaign.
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
    use crate::state_context::StateContext;

    impl Campaigns {
        fn inspect_path(&mut self, path: &std::path::Path) {
            self.set_form_path(&path.to_string_lossy());
            self.inspect_folder(&StateContext::new());
            self.wait_for_folder();
        }
    }

    #[test]
    fn copied_campaign_can_register_with_new_identities_and_kept_fields() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original");
        let copied = temp.path().join("copy");
        for folder in [&original, &copied] {
            std::fs::create_dir(folder).unwrap();
        }
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.name = "Original".into();
        campaigns.path = original.to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
        let campaign = campaigns.active_campaign().unwrap();
        let before = std::fs::read_to_string(original.join("Campaign.md"))
            .unwrap()
            .replace(
                "splat_schema:",
                "tags: [keep]\ncustom: {weather: rain}\nsplat_schema:",
            );
        std::fs::write(original.join("Campaign.md"), &before).unwrap();
        campaigns.set_form_name("New campaign");
        campaigns.inspect_path(&copied);
        std::fs::write(copied.join("Campaign.md"), &before).unwrap();
        assert!(campaigns.save_form().is_err());
        assert_eq!(campaigns.existing_name(), Some("Original"));
        assert!(
            campaigns.copy_ticket().is_none(),
            "Add must first show the newly arrived campaign"
        );
        let warning = campaigns.save_form().unwrap_err();
        assert!(
            warning.contains(&copied.display().to_string())
                && warning.contains("removes its D&D Beyond link"),
            "copy preflight names the destination and unlinking: {warning}"
        );
        let old = campaigns.copy_ticket().expect("Open offers a copy");
        campaigns.cancel_form();
        assert!(campaigns.copy_ticket().is_none(), "Cancel ends the offer");
        campaigns.set_form_name("New campaign");
        campaigns.inspect_path(&copied);
        assert_eq!(
            campaigns.register_campaign_copy(old),
            Err(design::results::ByTicket::Gone),
            "a stale press cannot reuse the same folder"
        );
        campaigns.commit_form();
        assert!(campaigns.copy_ticket().is_some());
        campaigns.reload_from_disk();
        assert!(
            campaigns.copy_ticket().is_none(),
            "Reload replaces the copy message"
        );
        campaigns.inspect_path(&copied);
        campaigns.set_form_name("");
        assert!(campaigns.save_form().is_err());
        let current = campaigns.copy_ticket().unwrap();
        campaigns.set_form_name("New campaign");
        assert_eq!(
            campaigns.copy_ticket(),
            Some(current),
            "typing the name keeps the offer"
        );
        campaigns.register_copy_now(old);
        assert_eq!(
            campaigns.copy_ticket(),
            Some(current),
            "a stale press cannot use a later offer"
        );
        assert_eq!(campaigns.all().len(), 1);
        assert_eq!(
            std::fs::read_to_string(copied.join("Campaign.md")).unwrap(),
            before
        );
        let broken = copied.join("Broken.md");
        std::fs::write(&broken, "---\nsplat_id: [\n---\n").unwrap();
        campaigns.register_copy_now(current);
        assert!(
            campaigns
                .error()
                .is_some_and(|words| { words.contains("Broken.md") && words.contains("campaign") }),
            "copy repair names the note and the campaign"
        );
        std::fs::remove_file(broken).unwrap();
        campaigns.register_campaign_copy(current).unwrap();
        assert_ne!(campaigns.active_campaign().unwrap().id, campaign.id);
        assert_eq!(campaigns.active_campaign().unwrap().name, "New campaign");
        let document = CampaignDocument::load(&campaigns.active_campaign().unwrap()).unwrap();
        let entry = splat::content::Entry::parse(&document.path, &document.text).unwrap();
        assert_eq!(entry.fields["tags"][0].as_str(), Some("keep"));
        assert_eq!(entry.fields["custom"]["weather"].as_str(), Some("rain"));
        assert_eq!(
            std::fs::read_to_string(original.join("Campaign.md")).unwrap(),
            before
        );
        let FormKept::CopyRegistered {
            copy: Some(copy), ..
        } = campaigns
            .results
            .get(&FormResult::Added(campaigns.active_id().unwrap()))
            .expect("the copy's result")
            .value()
        else {
            panic!("the result of a copy's registration");
        };
        copy.undo().unwrap();
        assert_eq!(
            std::fs::read_to_string(copied.join("Campaign.md")).unwrap(),
            before
        );
        // A write outside the form spent the receipt. A press from the earlier frame
        // still addresses the registration, but it cannot repeat the inverse.
        let ticket = campaigns.added_ticket();
        campaigns.end_superseded();
        assert!(
            campaigns.added_is_active()
                && campaigns.undo_campaign_copy(ticket).err().as_deref()
                    == Some(crate::content_workspace::UNDO_ENDED_REASON.as_str()),
            "a later write keeps the registration and blocks a stale Undo press"
        );
    }

    /// SD2: the copy's registration result is named, and its Undo follows it: the Undo's data
    /// lives in the result (`FormKept::CopyRegistered`). Build an encounter leaves it; Undo ends
    /// it. Another campaign keeps its own result. A plain add's result ends with Build.
    #[test]
    fn iter20_e_sd2_register_campaign_undo_follows_its_named_result() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original");
        let copied = temp.path().join("copy");
        let third = temp.path().join("third");
        for folder in [&original, &copied, &third] {
            std::fs::create_dir(folder).unwrap();
        }
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.name = "Original".into();
        campaigns.path = original.to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
        let first = campaigns.active_campaign().unwrap().id;
        let manifest = std::fs::read_to_string(original.join("Campaign.md")).unwrap();
        std::fs::write(copied.join("Campaign.md"), &manifest).unwrap();
        let register = |campaigns: &mut Campaigns| {
            campaigns.name = "Copy of Original".into();
            campaigns.inspect_path(&copied);
            assert!(campaigns.save_form().is_err());
            campaigns
                .register_campaign_copy(campaigns.copy_ticket().unwrap())
                .unwrap();
        };

        register(&mut campaigns);
        let result = "Added “Copy of Original” as a new campaign (a copy of a folder Splat knows). Its D&D Beyond link is off.";
        assert_eq!(campaigns.added(), Some(result), "SD2-named");

        campaigns.build_encounter(campaigns.active_id().unwrap());
        assert!(campaigns.wants_encounters);
        assert_eq!(campaigns.added(), Some(result), "SD2-build-keeps-result");

        // Another settings change while the result lives: Library registers a package.
        let package = crate::persistence::Module {
            id: uuid::Uuid::new_v4(),
            name: "Later package".into(),
            path: temp.path().join("later-package"),
        };
        std::fs::create_dir(&package.path).unwrap();
        campaigns.register_module(package.clone()).unwrap();

        campaigns
            .undo_campaign_copy(campaigns.added_ticket())
            .unwrap();
        assert!(campaigns.added().is_none(), "SD2-undo-ends");
        assert!(
            campaigns
                .modules()
                .iter()
                .any(|module| module.id == package.id),
            "SD2-undo-keeps-later-changes: {:?}",
            campaigns.modules()
        );
        let reloaded = Campaigns::at(temp.path().join("settings.json"));
        assert!(
            reloaded
                .modules()
                .iter()
                .any(|module| module.id == package.id),
            "SD2-undo-keeps-later-changes-on-disk"
        );
        assert_eq!(campaigns.all().len(), 1);
        assert_eq!(campaigns.active_campaign().unwrap().id, first);
        assert_eq!(
            std::fs::read_to_string(copied.join("Campaign.md")).unwrap(),
            manifest,
            "Undo puts the copy's own file back"
        );

        // An unrelated Add keeps this copy's inverse.
        register(&mut campaigns);
        let ticket = campaigns.added_ticket();
        campaigns.inspect_path(&copied);
        campaigns.save_form().unwrap();
        campaigns.name = "Third".into();
        campaigns.path = third.to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
        campaigns
            .undo_campaign_copy(ticket)
            .expect("A retained its own Undo after Add B");
        assert_eq!(campaigns.added(), Some("Added “Third”."));
        assert_eq!(
            std::fs::read_to_string(copied.join("Campaign.md")).unwrap(),
            manifest
        );

        // A plain add has no Undo: Build an encounter ends its result, as before.
        campaigns.build_encounter(campaigns.active_id().unwrap());
        assert!(campaigns.added().is_none());
    }

    /// SD2: Undo takes back only the copy's registration. A campaign the DM opened since stays
    /// active; the one active before the copy comes back only while the copy is still active.
    #[test]
    fn iter20_e_sd2_undo_keeps_a_campaign_opened_since() {
        let temp = tempfile::tempdir().unwrap();
        let (original, third, copied) = (
            temp.path().join("original"),
            temp.path().join("third"),
            temp.path().join("copy"),
        );
        for folder in [&original, &third, &copied] {
            std::fs::create_dir(folder).unwrap();
        }
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        for (name, folder) in [("Original", &original), ("Third", &third)] {
            campaigns.name = name.into();
            campaigns.path = folder.to_string_lossy().into_owned();
            campaigns.save_form().unwrap();
        }
        let first = campaigns.all()[0].id;
        let before_copy = campaigns.active_campaign().unwrap().id;
        assert_ne!(first, before_copy, "Third is active before the copy");
        // A save of Original's details changes its details only: Third stays open.
        let original_campaign = campaigns.all()[0].clone();
        campaigns.start_edit(&original_campaign, false);
        campaigns.name = "Original road".into();
        campaigns.save_form().unwrap();
        assert_eq!(campaigns.all()[0].name, "Original road");
        assert_eq!(
            campaigns.active_campaign().map(|c| c.id),
            Some(before_copy),
            "a save of another campaign's details opens nothing"
        );
        std::fs::copy(original.join("Campaign.md"), copied.join("Campaign.md")).unwrap();
        campaigns.name = "Copy".into();
        campaigns.inspect_path(&copied);
        assert!(campaigns.save_form().is_err());
        campaigns
            .register_campaign_copy(campaigns.copy_ticket().unwrap())
            .unwrap();
        campaigns.select(Some(first));
        campaigns
            .undo_campaign_copy(campaigns.added_ticket())
            .unwrap();
        assert_eq!(
            campaigns.active_campaign().map(|c| c.id),
            Some(first),
            "SD2-undo-keeps-opened-campaign"
        );
        assert_eq!(campaigns.all().len(), 2);
    }

    #[test]
    fn broken_campaign_manifest_does_not_hide_other_campaigns() {
        let temp = tempfile::tempdir().unwrap();
        let settings = temp.path().join("settings.json");
        let mut campaigns = Campaigns::at(settings.clone());
        for name in ["Broken", "Healthy"] {
            let folder = temp.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            campaigns.name = name.into();
            campaigns.path = folder.to_string_lossy().into_owned();
            campaigns.save_form().unwrap();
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
        let reopened = Campaigns::open_at(settings);
        assert_eq!(reopened.active_campaign(), Some(healthy));
        assert!(format!("{:?}", reopened.error).contains("Campaign copy.md"));
    }

    #[test]
    fn deleted_campaign_manifest_needs_explicit_repair_and_keeps_held_choices() {
        let temp = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(temp.path().join("settings.json"));
        campaigns.name = "Home".into();
        campaigns.path = temp.path().to_string_lossy().into_owned();
        campaigns.save_form().unwrap();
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
        let write = campaigns.write_campaign_again(&campaign).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        write.undo().unwrap();
        assert!(!path.exists());
        let write = campaigns.write_campaign_again(&campaign).unwrap();
        let outside = format!("{text}\nOutside notes.\n");
        std::fs::write(&path, &outside).unwrap();
        assert!(write.undo().is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), outside);
    }

    #[test]
    fn copied_package_folder_names_the_duplicate_identity_without_registering_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        let original = dir.path().join("original");
        let copied = dir.path().join("copy");
        std::fs::create_dir(&original).unwrap();
        std::fs::create_dir(&copied).unwrap();
        std::fs::write(
            original.join("Package.md"),
            crate::library::note_text("Ashen Marches", "package", Some("ashen")),
        )
        .unwrap();
        std::fs::copy(original.join("Package.md"), copied.join("Package.md")).unwrap();
        let module = crate::library::local_module(&original).unwrap();
        campaigns.register_module(module.clone()).unwrap();
        let before = std::fs::read(copied.join("Package.md")).unwrap();
        let error = campaigns
            .register_module(crate::library::local_module(&copied).unwrap())
            .unwrap_err();
        assert!(error.contains("same package identity as Ashen Marches"));
        assert!(error.contains(&module.id.to_string()));
        assert!(!error.contains("already registered"));
        assert_eq!(campaigns.modules().len(), 1);
        assert_eq!(std::fs::read(copied.join("Package.md")).unwrap(), before);
        let independent = crate::content_workspace::patch_fields(
            std::str::from_utf8(&before).unwrap(),
            &[("splat_id", Some(Uuid::new_v4().to_string().into()))],
        )
        .unwrap();
        std::fs::write(copied.join("Package.md"), &independent).unwrap();
        let error = campaigns
            .register_module(crate::library::local_module(&copied).unwrap())
            .unwrap_err();
        assert!(error.contains("namespace ashen is already registered"));
        assert_eq!(campaigns.modules().len(), 1);
        assert_eq!(
            std::fs::read_to_string(copied.join("Package.md")).unwrap(),
            independent
        );
    }

    #[test]
    fn import_and_reopen_preserve_campaign_identity_and_custom_settings() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("campaign");
        std::fs::create_dir(&folder).unwrap();
        let account = crate::dndbeyond::DndBeyond::listed_for_test(&[("12", "Remote name")]);
        let mut drafts = splat_content::recovery::Drafts::new(None);
        let settings = temp.path().join("settings.json");
        let mut campaigns = Campaigns::at(settings.clone());
        campaigns.set_form_name("An unfinished Add");
        let suggested = campaigns.form_words().1.to_owned();
        assert!(suggested.ends_with("An unfinished Add"));
        campaigns.begin_import("12", "Remote name");
        campaigns.path = folder.to_string_lossy().into_owned();
        campaigns.recover(&mut drafts, &account);
        drafts.restart();
        let mut campaigns = Campaigns::at(settings.clone());
        campaigns.recover(&mut drafts, &Default::default());
        assert!(!campaigns.import_open());
        assert_eq!(
            campaigns.form_words(),
            ("An unfinished Add", suggested.as_str())
        );
        campaigns.set_form_name("An unfinished Add revised");
        assert!(
            campaigns.path.ends_with("An unfinished Add revised"),
            "suggestions follow edits after restart"
        );
        campaigns.set_form_name("An unfinished Add");
        let walks = crate::content::work::folders_walked();
        campaigns.recover(&mut drafts, &account);
        assert_eq!(
            crate::content::work::folders_walked(),
            walks,
            "recovery skips discovery"
        );
        assert!(campaigns.importing("12"));
        campaigns.pause_import();
        campaigns.recover(&mut drafts, &Default::default());
        assert_eq!(
            campaigns.form_words(),
            ("An unfinished Add", suggested.as_str())
        );
        campaigns.recover(&mut drafts, &account);
        assert!(campaigns.importing("12"));
        assert_eq!(campaigns.path, folder.to_string_lossy());
        assert!(!folder.join("Campaign.md").exists());
        campaigns.inspect_path(&folder);
        campaigns.save_form().unwrap();
        let campaign = campaigns.active_campaign().unwrap();
        assert_eq!(
            campaigns.form_words(),
            ("An unfinished Add", suggested.as_str())
        );
        campaigns.start_edit(&campaign, false);
        campaigns.set_form_name("Changed name");
        campaigns.recover(&mut drafts, &account);
        drafts.restart();
        let mut campaigns = Campaigns::open_at(settings.clone());
        campaigns.recover(&mut drafts, &account);
        assert_eq!(campaigns.editing(), Some(campaign.id));
        assert_eq!(campaigns.name, "Changed name");
        assert_eq!(campaigns.active_campaign().unwrap(), campaign);
        campaigns.set_form_path("An unfinished folder");
        campaigns.reload_from_disk();
        assert_eq!(
            campaigns.form_words(),
            ("Changed name", "An unfinished folder")
        );
        // A failed reload leaves recovery waiting. When the file is readable again,
        // the pending Add must not write into the open details form.
        campaigns.recover(&mut drafts, &account);
        drafts.finish();
        let valid = std::fs::read(&settings).unwrap();
        std::fs::write(&settings, "{").unwrap();
        campaigns.reload_from_disk();
        assert!(!campaigns.writable());
        campaigns.recover(&mut drafts, &account);
        drafts.finish();
        std::fs::write(&settings, valid).unwrap();
        campaigns.reload_from_disk();
        campaigns.recover(&mut drafts, &account);
        assert_eq!(
            campaigns.form_words(),
            ("Changed name", "An unfinished folder")
        );
        // Import borrows both fields. The details and the local Add keep their own words.
        campaigns.begin_import("34", "Other campaign");
        campaigns.recover(&mut drafts, &account);
        campaigns.cancel_import();
        campaigns.recover(&mut drafts, &account);
        drafts.restart();
        let mut campaigns = Campaigns::open_at(settings);
        campaigns.recover(&mut drafts, &account);
        assert_eq!(campaigns.editing(), Some(campaign.id));
        assert_eq!(
            campaigns.form_words(),
            ("Changed name", "An unfinished folder")
        );
        campaigns.cancel_form();
        assert_eq!(
            campaigns.form_words(),
            ("An unfinished Add", suggested.as_str())
        );
        campaigns.cancel_form();
        campaigns.recover(&mut drafts, &account);
        assert!(drafts.is_empty());
        let file = folder.join("Campaign.md");
        let text = std::fs::read_to_string(&file).unwrap().replace(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_run_folder: Sessions/Combat",
        ) + "\nMy notes.\n";
        std::fs::write(&file, &text).unwrap();
        let mut reopened = Campaigns::at(temp.path().join("other-settings.json"));
        reopened.inspect_path(&folder);
        reopened.save_form().unwrap();
        assert_eq!(reopened.active_campaign(), Some(campaign));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        reopened.begin_import("34", "Other campaign");
        reopened.inspect_path(&folder);
        assert_eq!(
            reopened.error(),
            Some(OTHER_LINK),
            "link conflict before submission"
        );
        assert!(reopened.save_form().is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

        reopened.cancel_import();
        let other = temp.path().join("other");
        reopened.set_form_path(&folder.to_string_lossy());
        let (send, receive) = mpsc::channel();
        reopened.folder = Folder::Checking(receive);
        reopened.inspect_folder(&StateContext::new());
        assert!(
            send.send(Ok(None)).is_ok(),
            "a second check waits for the first"
        );
        reopened.set_form_path(&other.to_string_lossy());
        reopened.set_form_path(&folder.to_string_lossy());
        reopened.poll_folder();
        assert_eq!(
            reopened.add_action(),
            AddAction::Check,
            "returning to a path rejects its late answer"
        );

        let mut drafts = splat_content::recovery::Drafts::new(None);
        reopened.recover(&mut drafts, &account);
        drafts.restart();
        let mut manual = Campaigns::at(temp.path().join("manual-settings.json"));
        manual.recover(&mut drafts, &account);
        manual.set_form_name("Another heading");
        assert_eq!(
            manual.path,
            folder.to_string_lossy(),
            "manual path stays fixed after restart"
        );
    }

    #[test]
    fn resume_both_campaign_details_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut campaigns = Campaigns::at(path.clone());
        for name in ["North", "South"] {
            campaigns.set_form_name(name);
            campaigns.set_form_path(&dir.path().join(name).to_string_lossy());
            campaigns.save_form().unwrap();
        }
        let owners = campaigns.all().to_vec();
        let mut drafts = splat_content::recovery::Drafts::new(None);
        for campaign in &owners {
            campaigns.start_edit(campaign, false);
            campaigns.set_form_name(&format!("{} draft", campaign.name));
        }
        campaigns.recover(&mut drafts, &Default::default());
        drafts.restart();
        let mut campaigns = Campaigns::open_at(path);
        campaigns.recover(&mut drafts, &Default::default());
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
    fn one_to_one_links_replace_and_unlink_without_changing_other_campaigns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = Store::at(path.clone());
        let mut data = store.load().unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        for id in [first, second] {
            let folder = dir.path().join(id.to_string());
            std::fs::create_dir(&folder).unwrap();
            data.campaigns.push(Campaign::local(id, "Campaign", folder));
        }
        for campaign in &data.campaigns {
            CampaignDocument::new(campaign).unwrap().save().unwrap();
        }
        let mut campaigns = Campaigns::from_data(Some(store), data, true);
        campaigns.select(Some(first));
        campaigns.link(Some("12".into())).unwrap();
        campaigns.select(Some(second));
        assert_eq!(campaigns.linked_campaign("12").map(|c| c.id), Some(first));
        // A malformed ID cannot match a campaign with no link.
        assert!(campaigns.linked_campaign("not-a-number").is_none());
        assert!(campaigns.link(Some("12".into())).is_err());
        assert!(
            campaigns
                .active_campaign()
                .unwrap()
                .dndbeyond_campaign_id
                .is_none()
        );
        campaigns.link(Some("34".into())).unwrap();
        let manifest = dir.path().join(second.to_string()).join("Campaign.md");
        let before = std::fs::read(&manifest).unwrap();
        campaigns.set_selection_draft(Some(second));
        campaigns
            .cache_remote_name(second, "34", "Premature change")
            .unwrap();
        assert_eq!(
            std::fs::read(&manifest).unwrap(),
            before,
            "an automatic refresh cannot invalidate pending choices"
        );
        assert!(
            campaigns.link(None).is_err(),
            "a link edit cannot invalidate pending choices"
        );
        campaigns
            .cache_remote_name(first, "12", "Other campaign")
            .unwrap();
        assert_eq!(
            campaigns.all()[0].dndbeyond_campaign_name.as_deref(),
            Some("Other campaign")
        );
        campaigns.set_selection_draft(None);
        campaigns
            .cache_remote_name(second, "34", "Cached name")
            .unwrap();
        assert_eq!(
            Store::at(path.clone()).load().unwrap().campaigns[1]
                .dndbeyond_campaign_name
                .as_deref(),
            Some("Cached name")
        );
        campaigns.link(Some("56".into())).unwrap();
        // A response for the replaced link must not repopulate its old name.
        campaigns
            .cache_remote_name(second, "34", "Late name")
            .unwrap();
        assert!(
            campaigns
                .active_campaign()
                .unwrap()
                .dndbeyond_campaign_name
                .is_none()
        );
        campaigns
            .cache_remote_name(second, "56", "New name")
            .unwrap();
        let saved = Store::at(path.clone()).load().unwrap();
        assert_eq!(
            saved.campaigns[0].dndbeyond_campaign_id.as_deref(),
            Some("12")
        );
        assert_eq!(
            saved.campaigns[1].dndbeyond_campaign_id.as_deref(),
            Some("56")
        );
        campaigns.link(None).unwrap();
        assert!(
            Store::at(path.clone()).load().unwrap().campaigns[1]
                .dndbeyond_campaign_name
                .is_none()
        );
        campaigns.select(Some(first));
        campaigns.link(None).unwrap();
        campaigns.select(Some(second));
        campaigns.link(Some("12".into())).unwrap();
        assert_eq!(
            Store::at(path.clone()).load().unwrap().campaigns[1]
                .dndbeyond_campaign_id
                .as_deref(),
            Some("12")
        );
        // Review of PR 642: each result belongs to its campaign. The Link and folder pane's
        // footer as the page builds it (the GPUI `campaign_lines`): the campaign's messages, then
        // D&D Beyond's for the campaign open now; a press is done after it (`footer_act`).
        let mut dndbeyond =
            crate::dndbeyond::DndBeyond::listed_for_test(&[("12", "Watchtower"), ("34", "Harbor")]);
        let ctx = StateContext::new();
        let lines = |campaigns: &Campaigns, dndbeyond: &crate::dndbeyond::DndBeyond| {
            let frame = design::outcome::PaneFrame::new();
            let mut messages = design::outcome::Messages::<CampaignAct>::new();
            campaigns.footer_messages(&frame, &mut messages, false, None, "New session");
            let open = campaigns.active_campaign().map(|campaign| campaign.id);
            dndbeyond.footer_messages(&frame, &mut messages, open);
            messages.into_plain()
        };
        const SAVED: &str = "Campaign link saved.";
        const UNDO: &str = "Undo discard of Campaign details";
        let shows =
            |campaigns: &Campaigns, dndbeyond: &crate::dndbeyond::DndBeyond, words: &str| {
                lines(campaigns, dndbeyond).iter().any(|line| {
                    line.words.contains(words)
                        || line.undo.as_ref().is_some_and(|undo| undo.label == words)
                })
            };
        let minute = std::time::Duration::from_secs(60);
        let login = crate::auth::Login::new(0, crate::auth::Credentials::for_test(minute, minute));
        dndbeyond.poll(&ctx, 0, Some(&login), &mut campaigns);
        // A (the second campaign) unlinks: its result. B (the first, unlinked) opens: A's
        // result ends with the change, and it does not come back with A.
        dndbeyond.choose_link(&mut campaigns, None);
        assert!(
            shows(&campaigns, &dndbeyond, SAVED),
            "unlinking A says its result"
        );
        // The switcher opens B after `poll` ran (review of PR 665): the footer built before the
        // next `poll` reads the campaign open now, so A's result is not in it.
        campaigns.select(Some(first));
        assert!(
            !shows(&campaigns, &dndbeyond, SAVED),
            "A's link result showed in the frame B opened"
        );
        dndbeyond.poll(&ctx, 0, Some(&login), &mut campaigns);
        assert!(
            !shows(&campaigns, &dndbeyond, SAVED),
            "A's link result followed into B"
        );
        campaigns.select(Some(second));
        dndbeyond.poll(&ctx, 0, Some(&login), &mut campaigns);
        assert!(
            !shows(&campaigns, &dndbeyond, SAVED),
            "A's ended link result came back"
        );
        // What Undo of A must not touch, and A's saved folder (the draft adds `-a` to it).
        let stored = |campaigns: &Campaigns, id: Uuid| {
            campaigns
                .all()
                .iter()
                .find(|campaign| campaign.id == id)
                .map(|campaign| (campaign.name.clone(), campaign.path.clone()))
                .unwrap()
        };
        let b_stored = stored(&campaigns, first);
        let a_folder = stored(&campaigns, second).1.to_string_lossy().into_owned();
        // A's details: an edit of the name and the folder (review of PR 665: A's folder comes
        // back too), then Discard, keep A's draft with its Undo in A's own form.
        let a = campaigns.active_campaign().unwrap();
        campaigns.start_edit(&a, true);
        campaigns.set_form_name("Campaign A");
        campaigns.set_form_path(&format!("{a_folder}-a"));
        campaigns.discard_details();
        // Unrelated B: A's link changes (a result of its own). Undo of A then puts A's draft
        // back into A's form, and B's change and its result stay.
        dndbeyond.choose_link(&mut campaigns, Some("34".into()));
        assert!(
            shows(&campaigns, &dndbeyond, SAVED),
            "B's link change says its result"
        );
        let undo = lines(&campaigns, &dndbeyond)
            .iter()
            .find(|line| line.undo.as_ref().is_some_and(|undo| undo.label == UNDO))
            .and_then(|line| line.press_undo())
            .expect("the discard's Undo");
        campaigns.footer_act(undo);
        // Review of PR 688 (P1) and PR 693 (P2): after Undo, the open form is A's, its fields
        // hold A's draft, and B's stored details did not change.
        let (owner, (name, folder)) = (campaigns.editing(), campaigns.form_words());
        assert!(
            owner == Some(second)
                && name == "Campaign A"
                && folder == format!("{a_folder}-a")
                && stored(&campaigns, first) == b_stored,
            "Undo of A left the form or B wrong: form of {owner:?} (A is {second}), name {name:?}, \
             folder {folder:?}, B stored {:?}",
            stored(&campaigns, first)
        );
        assert!(
            shows(&campaigns, &dndbeyond, SAVED)
                && campaigns
                    .active_campaign()
                    .is_some_and(|campaign| campaign.dndbeyond_campaign_id.as_deref() == Some("34")),
            "Undo of A changed B's link or ended its result"
        );
        campaigns.discard_details();
        assert!(shows(&campaigns, &dndbeyond, UNDO));
        // A link attempt fails (the settings cannot be written): the failure is the newest
        // answer, and the older success ends.
        use std::os::unix::fs::PermissionsExt;
        let settings = path.parent().unwrap().to_path_buf();
        let mode = |path: &std::path::Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        mode(&path, 0o444);
        mode(&settings, 0o555);
        dndbeyond.choose_link(&mut campaigns, Some("12".into()));
        mode(&settings, 0o755);
        mode(&path, 0o644);
        assert!(
            dndbeyond.error_for_test().is_some() && !shows(&campaigns, &dndbeyond, SAVED),
            "a failed link left its older success beside the error ({:?})",
            dndbeyond.error_for_test()
        );
        // B opens and its Edit details opens B's form. A's draft is not B's: no Undo of it
        // shows there, and B's form keeps B's details.
        campaigns.select(Some(first));
        dndbeyond.poll(&ctx, 0, Some(&login), &mut campaigns);
        campaigns.start_edit(&campaigns.active_campaign().unwrap(), true);
        assert!(
            !shows(&campaigns, &dndbeyond, UNDO) && campaigns.name == "Campaign",
            "A's discarded draft offers its Undo in B's form (name {:?})",
            campaigns.name
        );
        // Back in A, the form shows its saved details and its own Undo.
        campaigns.select(Some(second));
        dndbeyond.poll(&ctx, 0, Some(&login), &mut campaigns);
        campaigns.start_edit(&campaigns.active_campaign().unwrap(), true);
        assert_eq!(campaigns.name, "Campaign");
        let undo = lines(&campaigns, &dndbeyond)
            .iter()
            .find_map(|line| line.press_undo())
            .expect("A retained its discard across B");
        campaigns.footer_act(undo);
        assert_eq!(campaigns.name, "Campaign A");
    }
    #[test]
    fn unregistering_remembers_legacy_names_and_finding_a_folder_restores_one_registration() {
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
        let reopened = Campaigns::open_at(temp.path().join("settings.json"));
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

    /// G137, G138: the first import proposes a folder the DM can find (`Splat` in their
    /// Documents folder, not the settings folder), and the kept line names it whole,
    /// `Will create <path>` (`form_preview`; the GPUI form draws it). A local add makes a
    /// missing folder, as its words say; a folder name alone is refused, and makes nothing.
    #[test]
    fn import_form_names_the_proposed_folder_whole() {
        let temp = tempfile::tempdir().unwrap();
        let settings = temp
            .path()
            .join("a-long-folder-of-settings/with/several/levels/settings");
        let mut campaigns = Campaigns::at(settings.join("settings.json"));
        campaigns.begin_import("7", "Salt Road");
        let proposed = crate::hermetic::documents()
            .unwrap()
            .join("Splat/Salt Road");
        assert_eq!(std::path::Path::new(&campaigns.path), proposed);
        assert_eq!(
            campaigns.form_preview(),
            Some(proposed.display().to_string())
        );
        // The form opens for that campaign, with the name field taking the keyboard.
        assert!(campaigns.importing("7") && campaigns.take_focus_name());
        campaigns.cancel_import();
        // A local add: `Will create` is true.
        let folder = temp.path().join("new/Copper Coast");
        campaigns.name = "Copper Coast".into();
        campaigns.path = "Copper Coast".into();
        assert_eq!(campaigns.form_preview(), None, "no whole path, no preview");
        assert!(campaigns.save_form().is_err());
        assert!(!std::path::Path::new("Copper Coast").exists());
        // A relative path that exists is refused too: it would mean wherever Splat started.
        let count = campaigns.data.campaigns.len();
        campaigns.path = ".".into();
        assert_eq!(
            campaigns.save_form().err().as_deref(),
            Some("Enter the full folder path or choose a folder."),
            "an existing relative path is refused"
        );
        assert_eq!(campaigns.data.campaigns.len(), count);
        campaigns.inspect_path(&folder);
        assert_eq!(campaigns.form_preview(), Some(folder.display().to_string()));
        campaigns.save_form().unwrap();
        assert!(folder.join("Campaign.md").is_file());
        assert_eq!(campaigns.active_campaign().unwrap().name, "Copper Coast");
    }
}
