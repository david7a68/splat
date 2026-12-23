//! The dialog that copies a Library entry to a package or a campaign.
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, CopyPlan, CopySource, EntryUse, Made, WholePackages,
        check_destination, note_id,
    },
    library::{OwnerKey, copy_folder},
    lookup::EntryFile,
    state_context::StateContext,
};
use splat::content::Entry;
use splat_content::recovery;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use uuid::Uuid;

#[derive(serde::Serialize, serde::Deserialize)]
struct Checkpoint {
    #[serde(flatten)]
    current: CopyDraft,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    others: Vec<CopyDraft>,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct CopyDraft {
    path: String,
    text: String,
    root: Option<PathBuf>,
    campaign: Option<Uuid>,
    destination: Option<(bool, Uuid)>,
    name: String,
    folder: String,
    not_used: bool,
}

impl CopyDraft {
    fn key(&self) -> String {
        format!("{:?}:{}:{:?}", self.root, self.path, note_id(&self.text))
    }

    fn source(&self, campaigns: &Campaigns) -> Option<CopySource> {
        if self.campaign.is_some() && campaigns.active_id() != self.campaign {
            return None;
        }
        Some(CopySource {
            entry: Entry::parse(&self.path, &self.text).ok()?,
            text: self.text.clone(),
            root: self.root.clone(),
            campaign: self.campaign.and_then(|_| campaigns.active_campaign()),
        })
    }
}

/// The copies that the DM started and did not finish.
#[derive(Default)]
pub struct CopyDrafts {
    editor: recovery::Editor,
    campaign: Option<Uuid>,
    paused: Vec<CopyDraft>,
    checkpoint: recovery::Checkpoint<Option<CopyDraft>>,
    discarded: Option<CopyDraft>,
}

impl CopyDrafts {
    /// Each unfinished copy: its key and what to call it.
    pub fn paused(&self, campaigns: &Campaigns) -> Vec<(String, String)> {
        let destinations = destinations(campaigns);
        let line = |draft: &CopyDraft| {
            let to = destinations
                .iter()
                .find(|d| Some(d.key()) == draft.destination)
                .map_or_else(|| "Choose a destination".to_owned(), Destination::words);
            let root = draft.root.as_deref().and_then(Path::file_name);
            let source = match root {
                Some(root) => format!("{}/{}", root.to_string_lossy(), draft.path),
                None => draft.path.clone(),
            };
            (draft.key(), format!("Copy · {source} → {to}"))
        };
        self.paused.iter().map(line).collect()
    }

    pub fn resume(
        &mut self,
        key: &str,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) -> Option<CopyDialog> {
        let draft = self.paused.iter().find(|draft| draft.key() == key)?;
        let source = draft.source(campaigns)?;
        Some(self.open(source, campaigns, ctx))
    }

    pub fn open(
        &mut self,
        source: CopySource,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) -> CopyDialog {
        let paused = self.paused.iter().enumerate().find_map(|(at, draft)| {
            let same = draft.path == source.entry.path && draft.root == source.root;
            let old = same.then(|| draft.source(campaigns))??;
            (old.entry.id == source.entry.id).then_some((at, old))
        });
        if let Some((at, old)) = paused {
            self.checkpoint = Default::default();
            return CopyDialog::restored(old, self.paused.remove(at), campaigns, ctx);
        }
        CopyDialog::new(source, campaigns, ctx)
    }

    pub fn pause(&mut self, dialog: &CopyDialog) {
        if dialog.changed() {
            self.checkpoint = Default::default();
            self.paused.push(dialog.inputs());
        }
    }

    pub fn recover(
        &mut self,
        open: &mut Option<CopyDialog>,
        drafts: &mut recovery::Drafts,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) {
        if drafts.campaign() != self.campaign {
            *self = Self {
                campaign: drafts.campaign(),
                ..Default::default()
            };
        }
        let (claim, waiting) =
            drafts.claim::<Checkpoint>(&self.editor, recovery::Kind::LIBRARY_COPY);
        if let Some(work) = waiting {
            if open.is_none()
                && let Some(source) = work.current.source(campaigns)
            {
                let dialog = CopyDialog::restored(source, work.current, campaigns, ctx);
                *open = Some(dialog);
                self.paused = work.others;
                self.checkpoint = Default::default();
                claim.unchanged(drafts);
            }
            return;
        }
        let current = open
            .as_ref()
            .filter(|dialog| dialog.changed())
            .map(CopyDialog::inputs);
        let key = match &current {
            Some(inputs) => Some(Some(inputs.clone())),
            None => (!self.paused.is_empty()).then_some(None),
        };
        self.checkpoint.capture(claim, drafts, key, || {
            let mut others = self.paused.clone();
            let current = current.or_else(|| others.pop())?;
            Some(Checkpoint { current, others })
        });
    }

    pub fn discard(&mut self, dialog: &mut CopyDialog) {
        if dialog.changed() {
            self.discarded = Some(dialog.inputs());
            dialog.name = dialog.source.entry.name.clone();
            dialog.folder = copy_folder(&dialog.source.entry).to_owned();
            dialog.destination = dialog.first_destination;
            dialog.not_used = false;
            dialog.plan = None;
        }
    }

    pub fn can_undo_discard(&self, dialog: &CopyDialog) -> bool {
        !dialog.changed()
            && self.discarded.as_ref().is_some_and(|old| {
                old.path == dialog.source.entry.path
                    && old.root == dialog.source.root
                    && old.text == dialog.source.text
            })
    }

    pub fn undo_discard(&mut self, dialog: &mut CopyDialog) {
        if self.can_undo_discard(dialog)
            && let Some(draft) = self.discarded.take()
        {
            dialog.restore(draft);
        }
    }
}

enum Loading<T> {
    Checking(mpsc::Receiver<Result<T, String>>),
    Ready(T),
    Failed(String),
}

impl<T> Loading<T> {
    fn poll(&mut self) {
        if let Self::Checking(rx) = self {
            *self = match rx.try_recv() {
                Ok(Ok(value)) => Self::Ready(value),
                Ok(Err(error)) => Self::Failed(error),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Self::Failed("Content loading stopped.".into()),
            };
        }
    }
}

struct Contents {
    catalogue: Arc<Catalogue>,
    whole: WholePackages,
}

fn load(source: &CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Loading<Contents> {
    let modules = campaigns.modules().to_vec();
    let campaign = source.campaign.clone();
    let active = campaigns.active_campaign();
    Loading::Checking(ctx.background(move || {
        let catalogue = Catalogue::load(&modules, campaign.as_ref())?;
        let whole = active
            .and_then(|active| CampaignDocument::load_with_modules(&active, &modules).ok())
            .map(|document| document.whole_packages(&catalogue))
            .unwrap_or_default();
        Ok(Contents { catalogue, whole })
    }))
}

/// A finished copy: its result, and where to go on.
pub struct Copied {
    pub id: Uuid,
    pub name: String,
    /// The campaign or the package, with the folder.
    pub place: String,
    pub words: String,
    /// The file of the copy. `made` also has the entries that it takes along.
    pub path: PathBuf,
    pub made: Made,
    /// The changed folder.
    pub root: PathBuf,
    /// The source, unless the copy is in another campaign.
    pub original: Option<EntryFile>,
}

pub struct CopyDialog {
    pub source: CopySource,
    first_destination: Option<(bool, Uuid)>,
    pub destination: Option<(bool, Uuid)>,
    pub name: String,
    pub folder: String,
    pub not_used: bool,
    pub focus_name: bool,
    pub review_files: bool,
    contents: Loading<Contents>,
    plan: Option<Result<CopyPlan, String>>,
}

impl CopyDialog {
    pub fn new(source: CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Self {
        let from = source.campaign.as_ref().map(|c| c.id);
        let destination = campaigns
            .active_id()
            .filter(|active| from != Some(*active))
            .map(|active| (true, active));
        Self {
            contents: load(&source, campaigns, ctx),
            first_destination: destination,
            destination,
            name: source.entry.name.clone(),
            folder: copy_folder(&source.entry).to_owned(),
            not_used: false,
            focus_name: true,
            review_files: false,
            plan: None,
            source,
        }
    }

    fn restored(
        source: CopySource,
        draft: CopyDraft,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) -> Self {
        let mut dialog = Self::new(source, campaigns, ctx);
        dialog.restore(draft);
        dialog
    }

    fn restore(&mut self, draft: CopyDraft) {
        self.destination = draft.destination;
        self.name = draft.name;
        self.folder = draft.folder;
        self.not_used = draft.not_used;
        self.plan = None;
        self.focus_name = true;
    }

    pub fn changed(&self) -> bool {
        self.destination != self.first_destination
            || self.name != self.source.entry.name
            || self.folder != copy_folder(&self.source.entry)
            || self.not_used
    }

    fn inputs(&self) -> CopyDraft {
        CopyDraft {
            path: self.source.entry.path.clone(),
            text: self.source.text.clone(),
            root: self.source.root.clone(),
            campaign: self.source.campaign.as_ref().map(|c| c.id),
            destination: self.destination,
            name: self.name.clone(),
            folder: self.folder.clone(),
            not_used: self.not_used,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        matches!(self.contents, Loading::Checking(_))
    }

    /// Reads the contents and the destination again.
    pub fn retry(&mut self, campaigns: &Campaigns, ctx: &StateContext) {
        self.plan = None;
        self.contents = load(&self.source, campaigns, ctx);
    }

    /// Changes an answer, so the copy is planned again.
    pub fn edit(&mut self, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.plan = None;
    }

    pub fn selected<'a>(&self, destinations: &'a [Destination]) -> Option<&'a Destination> {
        destinations
            .iter()
            .find(|d| Some(d.key()) == self.destination)
    }

    /// Plans the copy. Returns what it still waits for.
    pub fn prepare(&mut self, destinations: &[Destination]) -> Option<&'static str> {
        self.contents.poll();
        let contents = match &self.contents {
            Loading::Ready(contents) => contents,
            Loading::Checking(_) => return Some("Checking content dependencies…"),
            Loading::Failed(_) => return None,
        };
        let Some(to) = self.selected(destinations) else {
            self.plan = None;
            return Some("Choose a destination first.");
        };
        if self.plan.is_none() {
            let campaign = to.campaign.then_some(to.id);
            let (source, contents) = (&self.source, &contents.catalogue);
            let plan = CopyPlan::review(
                source,
                &to.path,
                campaign,
                &self.name,
                &self.folder,
                contents,
            );
            self.plan = Some(plan);
        }
        None
    }

    pub fn plan(&self) -> Option<&CopyPlan> {
        self.plan.as_ref()?.as_ref().ok()
    }

    pub fn error(&self) -> Option<&str> {
        match (&self.contents, &self.plan) {
            (Loading::Failed(error), _) | (_, Some(Err(error))) => Some(error),
            _ => None,
        }
    }

    /// The campaign uses every entry of the destination package.
    pub fn whole(&self, to: &Destination) -> bool {
        !to.campaign
            && matches!(&self.contents, Loading::Ready(contents) if contents.whole.contains(&to.id))
    }

    pub fn choice_block(&self, to: &Destination, campaigns: &Campaigns) -> Option<&'static str> {
        let Loading::Ready(contents) = &self.contents else {
            return None;
        };
        contents
            .whole
            .blocked(to.owner(), !self.not_used, campaigns)
    }

    /// Write the planned copy. The dialog has the reason when it cannot.
    pub fn create(&mut self, campaigns: &Campaigns) -> Option<Copied> {
        let destinations = destinations(campaigns);
        let to = self.selected(&destinations);
        if to.is_some_and(|to| self.choice_block(to, campaigns).is_some()) {
            return None;
        }
        let (Some(Ok(plan)), Loading::Ready(contents)) = (&self.plan, &self.contents) else {
            return None;
        };
        let written = to
            .ok_or_else(|| "Destination is no longer registered.".to_owned())
            .and_then(|to| {
                check_destination(&to.path, to.id, to.campaign)?;
                if to.path != plan.root {
                    return Err("Destination folder changed. Review the copy again.".into());
                }
                let written =
                    contents
                        .whole
                        .create(to.owner(), !self.not_used, campaigns, || plan.save_act())?;
                Ok((to, written))
            });
        let (to, ((entry, act), usage)) = match written {
            Ok(written) => written,
            Err(error) => {
                self.plan = Some(Err(error));
                return None;
            }
        };
        let mut made = Made::new(act, &plan.root, campaigns);
        let two_kinds = destinations
            .iter()
            .any(|other| other.campaign != to.campaign && other.label == to.label);
        let mut place = if two_kinds {
            to.words()
        } else {
            to.label.clone()
        };
        if let Some((folder, _)) = plan.relative.rsplit_once('/') {
            place = format!("{place}/{folder}");
        }
        let names: Vec<_> = std::iter::once(&entry.name)
            .chain(plan.shared.iter().map(|copy| &copy.name))
            .map(|name| format!("“{name}”"))
            .collect();
        let mut words = format!("Copied {} to {place}.", names.join(", "));
        let mut original = self.source_file(campaigns);
        match usage {
            EntryUse::Active(_, Some(choice)) => made = made.with_choice(*choice),
            EntryUse::Active(..) => {}
            EntryUse::ChoiceFailed(_, why) => words.push_str(&format!(
                " Splat could not choose it for this campaign. {why} Choose it in Campaign → Packages."
            )),
            EntryUse::Elsewhere if to.campaign => {
                original = None;
                words.push_str(&format!(" Open {} to edit it.", to.label));
            }
            EntryUse::Elsewhere => {}
        }
        Some(Copied {
            id: entry.id,
            name: entry.name.clone(),
            place,
            words,
            path: plan.root.join(&plan.relative),
            made,
            root: plan.root.clone(),
            original,
        })
    }

    fn source_file(&self, campaigns: &Campaigns) -> Option<EntryFile> {
        let owner = match (&self.source.campaign, &self.source.root) {
            (Some(campaign), _) => OwnerKey::Campaign(campaign.id),
            (None, None) => OwnerKey::Builtin,
            (None, Some(root)) => {
                let package = campaigns.modules().iter().find(|m| m.path == *root)?;
                OwnerKey::Package(package.id)
            }
        };
        Some(EntryFile {
            folder: (&owner).into(),
            path: self.source.entry.path.clone(),
            id: self.source.entry.id,
            heading: None,
        })
    }

    pub fn same_name_warning(&self) -> Option<String> {
        let (campaign, _) = self.destination?;
        let source = self.source.entry.name.trim().to_lowercase();
        name_taken_warning(&self.name, campaign, |lower| lower == source)
    }
}

pub struct Destination {
    pub id: Uuid,
    pub campaign: bool,
    pub path: PathBuf,
    pub label: String,
}

impl Destination {
    fn owner(&self) -> OwnerKey {
        match self.campaign {
            true => OwnerKey::Campaign(self.id),
            false => OwnerKey::Package(self.id),
        }
    }

    pub fn key(&self) -> (bool, Uuid) {
        (self.campaign, self.id)
    }

    pub fn words(&self) -> String {
        let kind = if self.campaign { "Campaign" } else { "Package" };
        format!("{kind} · {}", self.label)
    }
}

pub fn destinations(campaigns: &Campaigns) -> Vec<Destination> {
    let packages = campaigns
        .labeled_packages()
        .map(|(package, label)| (false, package.id, &package.path, label));
    let owned = campaigns
        .labeled_campaigns()
        .map(|(campaign, label)| (true, campaign.id, &campaign.path, label));
    packages
        .chain(owned)
        .map(|(campaign, id, path, label)| Destination {
            id,
            campaign,
            path: path.clone(),
            label,
        })
        .collect()
}

pub fn name_taken_warning(
    name: &str,
    campaign_copy: bool,
    taken: impl FnOnce(&str) -> bool,
) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && taken(&name.to_lowercase())).then(|| {
        let effect = if campaign_copy {
            "Name links in the campaign prefer the copy over the original."
        } else {
            "If the campaign uses both, name links ask you to choose."
        };
        format!("Another entry has the name “{name}”. {effect} ID links keep their target.")
    })
}
