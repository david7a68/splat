//! The dialog that copies a Library entry to a package or a campaign.
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, CopyPlan, CopyRefusal, CopySource, EntryUse, Made,
        WholePackages, check_destination, note_id,
    },
    library::{OwnerKey, copy_folder, read_disk},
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

    /// The entry as its file has it now, else as it was when the copy began.
    fn source(&self, campaigns: &Campaigns) -> Option<CopySource> {
        if self.campaign.is_some() && campaigns.active_id() != self.campaign {
            return None;
        }
        let file = self.root.as_deref();
        let file = file.and_then(|root| read_disk(root, &self.path).ok()?);
        let file = file.filter(|text| note_id(text) == note_id(&self.text));
        let read = |text: String| Some((Entry::parse(&self.path, &text).ok()?, text));
        let (entry, text) = file.and_then(read).or_else(|| read(self.text.clone()))?;
        Some(CopySource {
            entry,
            text,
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
        let paused = self.paused.iter().position(|draft| {
            draft.path == source.entry.path
                && draft.root == source.root
                && note_id(&draft.text) == note_id(&source.text)
        });
        if let Some(at) = paused {
            self.checkpoint = Default::default();
            return CopyDialog::restored(source, self.paused.remove(at), campaigns, ctx);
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
            dialog.review = Review::Due;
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

/// What Splat knows about the copy that the answers ask for.
enum Review {
    Due,
    Ready,
    /// The name or the folder needs another word.
    Unfit(&'static str),
    /// Splat could not check or write the copy.
    Refused(String),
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
    /// The Library can open the copy. It does not show another campaign.
    pub opens: bool,
    /// The source, when the Library still has its folder.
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
    review: Review,
    /// The last copy that Splat could plan. It keeps its place in the dialog until the next one.
    plan: Option<CopyPlan>,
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
            review: Review::Due,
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
        self.review = Review::Due;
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

    /// The dialog as it opens. Its check of the contents runs until the answer is dropped.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold(&mut self) -> impl Sized + use<> {
        let (answer, checking) = mpsc::channel();
        self.contents = Loading::Checking(checking);
        self.review = Review::Due;
        self.plan = None;
        answer
    }

    /// Reads the entry, the contents and the destination again.
    pub fn retry(&mut self, campaigns: &Campaigns, ctx: &StateContext) {
        if let Some(source) = self.inputs().source(campaigns) {
            self.source = source;
        }
        self.review = Review::Due;
        self.contents = load(&self.source, campaigns, ctx);
    }

    /// Changes an answer, so the copy is planned again.
    pub fn edit(&mut self, edit: impl FnOnce(&mut Self)) {
        edit(self);
        self.review = Review::Due;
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
            self.review = Review::Due;
            self.plan = None;
            return Some("Choose a destination first.");
        };
        if matches!(self.review, Review::Due) {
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
            self.review = match plan {
                Ok(plan) => {
                    self.plan = Some(plan);
                    Review::Ready
                }
                Err(CopyRefusal::Words(why)) => Review::Unfit(why),
                Err(CopyRefusal::Check(why)) => Review::Refused(why),
            };
        }
        match self.review {
            Review::Unfit(why) => Some(why),
            _ => None,
        }
    }

    /// The copy that the answers ask for.
    pub fn plan(&self) -> Option<&CopyPlan> {
        self.last_plan()
            .filter(|_| matches!(self.review, Review::Ready))
    }

    pub fn last_plan(&self) -> Option<&CopyPlan> {
        self.plan.as_ref()
    }

    /// A failure that another try can end.
    pub fn error(&self) -> Option<&str> {
        match (&self.contents, &self.review) {
            (Loading::Failed(error), _) | (_, Review::Refused(error)) => Some(error),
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
        let (Some(plan), Loading::Ready(contents)) = (self.plan(), &self.contents) else {
            return None;
        };
        let written = to
            .ok_or_else(|| "The place to copy to is no longer in Splat.".to_owned())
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
                self.review = Review::Refused(error);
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
        let mut opens = true;
        match usage {
            EntryUse::Active(_, Some(choice)) => made = made.with_choice(*choice),
            EntryUse::Active(..) => {}
            EntryUse::ChoiceFailed(_, why) => words.push_str(&format!(
                " Splat could not choose it for this campaign. {why} Choose it in Campaign → Packages."
            )),
            EntryUse::Elsewhere if to.campaign => {
                opens = false;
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
            opens,
            original: self.source_file(campaigns),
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
            "In this campaign, links by name then open the copy."
        } else {
            "If a campaign uses both, a link by name asks which one to open."
        };
        format!("Another entry has this name. {effect} Links with an id do not change.")
    })
}
