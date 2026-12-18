#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, CopyPlan, CopySource, EntryUse, Made, check_destination},
    design::memo::{Revised, Revision},
    library::OwnerKey,
};
use std::{
    borrow::Cow,
    path::PathBuf,
    sync::{Arc, mpsc},
};
use uuid::Uuid;

/// Only the inputs survive. The dependency check and copy plan must use the
/// current catalogue and compare the source against the original bytes.
#[derive(serde::Serialize, serde::Deserialize)]
struct Checkpoint<'a, T = CopyDraft> {
    #[serde(flatten)]
    current: T,
    #[serde(default, skip_serializing_if = "<[CopyDraft]>::is_empty")]
    others: Cow<'a, [CopyDraft]>,
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct CopyDraft<T = String> {
    path: String,
    text: T,
    root: Option<PathBuf>,
    campaign: Option<Uuid>,
    destination: Option<(bool, Uuid)>,
    name: String,
    folder: String,
    not_used: bool,
}

#[derive(Default)]
pub struct CopyDrafts {
    editor: splat_content::recovery::Editor,
    campaign: Option<Uuid>,
    paused: Vec<CopyDraft>,
    checkpoint: splat_content::recovery::Checkpoint<Option<CopyDraft<Revision>>>,
    discarded: crate::design::Results<SourceFile, CopyDraft>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SourceFile(Option<PathBuf>, String, Option<Uuid>);
impl SourceFile {
    pub fn key(&self) -> String {
        format!("{:?}:{}:{:?}", self.0, self.1, self.2)
    }
}
crate::design::results::result_scope!(SourceFile, ());

impl crate::design::results::Kept for CopyDraft {
    type Owner = SourceFile;
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Self::Owner {
        SourceFile(
            self.root.clone(),
            self.path.clone(),
            crate::content_workspace::note_id(&self.text),
        )
    }
}

impl CopyDraft {
    fn source(&self, campaigns: &Campaigns) -> Option<CopySource> {
        if self
            .campaign
            .is_some_and(|id| campaigns.active_id() != Some(id))
        {
            return None;
        }
        Some(CopySource {
            entry: splat::content::Entry::parse(&self.path, &self.text).ok()?,
            text: self.text.clone(),
            root: self.root.clone(),
            campaign: self.campaign.and_then(|_| campaigns.active_campaign()),
        })
    }
}

impl CopyDrafts {
    /// Resolve the original input again on resume. Even after a move the
    /// form stays readable and save checks the original source bytes.
    pub fn paused(&self, campaigns: &Campaigns) -> Vec<(SourceFile, String)> {
        use crate::design::results::Kept;
        let destinations = CopyDialog::destinations(campaigns);
        self.paused
            .iter()
            .map(|draft| {
                let to = destinations
                    .iter()
                    .find(|d| Some(d.key()) == draft.destination)
                    .map_or_else(|| "Choose a destination".to_owned(), Destination::words);
                let source = draft
                    .root
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map_or_else(
                        || draft.path.clone(),
                        |root| format!("{}/{}", root.to_string_lossy(), draft.path),
                    );
                (draft.owner(), format!("Copy · {source} → {to}"))
            })
            .collect()
    }

    pub fn resume(
        &mut self,
        file: &SourceFile,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) -> Option<CopyDialog> {
        use crate::design::results::Kept;
        let source = self
            .paused
            .iter()
            .find(|draft| draft.owner() == *file)?
            .source(campaigns)?;
        Some(self.open(source, None, campaigns, ctx))
    }

    /// A new plan must still check the original source bytes, including after Escape.
    pub fn open(
        &mut self,
        source: CopySource,
        package: Option<Uuid>,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) -> CopyDialog {
        let paused = self.paused.iter().enumerate().find_map(|(at, draft)| {
            if draft.path != source.entry.path || draft.root != source.root {
                return None;
            }
            let old = draft.source(campaigns)?;
            (old.entry.id == source.entry.id).then_some((at, old))
        });
        if let Some((at, old)) = paused {
            let mut dialog = CopyDialog::new(old, campaigns, ctx);
            dialog.restore(self.resume_paused(at));
            return dialog;
        }
        let mut dialog = CopyDialog::new(source, campaigns, ctx);
        if let Some(package) = package {
            dialog.prefer_package(package);
        }
        dialog
    }

    pub fn pause(&mut self, dialog: &CopyDialog) {
        if dialog.changed() {
            self.checkpoint = Default::default();
            self.paused.push(dialog.inputs());
        }
    }

    fn resume_paused(&mut self, at: usize) -> CopyDraft {
        self.checkpoint = Default::default();
        self.paused.remove(at)
    }

    pub fn recover(
        &mut self,
        open: &mut Option<CopyDialog>,
        drafts: &mut splat_content::recovery::Drafts,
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
            drafts.claim::<Checkpoint>(&self.editor, splat_content::recovery::Kind::LIBRARY_COPY);
        if let Some(work) = waiting {
            if open.is_some() {
                return;
            }
            let Some(source) = work.current.source(campaigns) else {
                return;
            };
            let mut dialog = CopyDialog::new(source, campaigns, ctx);
            dialog.restore(work.current);
            self.paused = work.others.into_owned();
            self.checkpoint = Default::default();
            *open = Some(dialog);
            claim.unchanged(drafts);
            return;
        }
        let current = open.as_ref().filter(|dialog| {
            dialog.saved().is_none()
                && (dialog.changed() || self.discarded.get(&dialog.file()).is_none())
        });
        // The immutable source has one revision for the life of the dialog.
        if let Some(dialog) = current {
            let inputs = dialog.with_source(dialog.source.revision());
            self.checkpoint
                .capture(claim, drafts, Some(Some(inputs)), || Checkpoint {
                    current: dialog.with_source(dialog.source.text.as_str()),
                    others: Cow::Borrowed(&self.paused),
                });
        } else {
            let paused = self.paused.split_last();
            self.checkpoint
                .capture(claim, drafts, paused.map(|_| None), || {
                    paused.map(|(current, others)| Checkpoint {
                        current,
                        others: Cow::Borrowed(others),
                    })
                });
        }
    }

    pub fn discard(&mut self, dialog: &mut CopyDialog) {
        if dialog.changed() {
            self.discarded.record(dialog.inputs());
            dialog.name = dialog.source.entry.name.clone();
            dialog.folder.clear();
            dialog.destination = dialog.initial_destination;
            dialog.not_used = false;
            dialog.stage = Stage::Planning;
        }
    }

    pub fn discard_result(
        &mut self,
        dialog: &CopyDialog,
    ) -> Option<crate::design::outcome::plain::PlainLine<()>> {
        use crate::design::outcome::{
            KeptOutcome, Notice, PaneFrame, UndoStep, Verb, discarded_draft,
        };
        let file = dialog.file();
        if dialog.changed()
            || dialog.saved().is_some()
            || self
                .discarded
                .get(&file)
                .is_some_and(|old| old.value().text != dialog.source.text)
        {
            self.discarded.owner_changed(&file);
            return None;
        }
        Some(
            self.discarded
                .get(&file)?
                .outcome(&PaneFrame::new(), |old| {
                    let name = if old.name.trim().is_empty() {
                        dialog.source_name()
                    } else {
                        old.name.as_str()
                    };
                    KeptOutcome::Notice(
                        Notice::new(discarded_draft(name)),
                        UndoStep::of(Verb::Discard, name).pressed_as(()),
                    )
                })
                .into_plain(),
        )
    }

    pub fn undo_discard(
        &mut self,
        dialog: &mut CopyDialog,
        ticket: crate::design::results::Ticket,
    ) {
        use crate::design::results::Kept;
        if !dialog.changed()
            && dialog.saved().is_none()
            && let Ok((draft, ())) = self.discarded.undo(&ticket, &()).apply(|old| {
                (old.owner() == dialog.file() && old.text == dialog.source.text)
                    .then_some(())
                    .ok_or(())
            })
        {
            dialog.restore(draft);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Destination walks started on background threads by the dialog.
    pub static INSPECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Editing a field changes the plan, never the outcome of loading the catalogue.
enum Loading<T> {
    Checking(mpsc::Receiver<Result<T, String>>),
    Ready(T),
    Failed(String),
}

struct CopyCatalogue {
    source: Arc<Catalogue>,
    whole: crate::content_workspace::WholePackages,
}

impl<T> Loading<T> {
    fn poll(&mut self) {
        if let Self::Checking(rx) = self {
            *self = match rx.try_recv() {
                Ok(Ok(value)) => Self::Ready(value),
                Ok(Err(error)) => Self::Failed(error),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Self::Failed("Content loading stopped.".into())
                }
                Err(mpsc::TryRecvError::Empty) => return,
            };
        }
    }
}

type Dependencies = Loading<CopyCatalogue>;

impl Dependencies {
    fn load(source: &CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Self {
        let modules = campaigns.modules().to_vec();
        let campaign = source.campaign.clone();
        let active = campaigns.active_campaign();
        Self::Checking(ctx.background(move || {
            let source = Catalogue::load(&modules, campaign.as_ref())?;
            let whole = active
                .as_ref()
                .and_then(|active| {
                    crate::content_workspace::CampaignDocument::load_with_modules(active, &modules)
                        .ok()
                })
                .map(|doc| doc.whole_packages(&source))
                .unwrap_or_default();
            Ok(CopyCatalogue { source, whole })
        }))
    }
}

/// Only a reviewed plan can write notes. A failed campaign choice is already a saved copy.
enum Stage {
    Planning,
    Blocked(String),
    Ready(Arc<Revised<Review>>),
    Saved(Box<SavedCopy>),
}

/// What the Copy button and Enter offered in one frame. The campaign choice
/// can change independently of the files, without rebuilding the plan.
#[derive(Clone)]
pub struct Approval {
    review: Arc<Revised<Review>>,
    used: bool,
}

impl Approval {
    pub fn review(&self) -> &Review {
        &self.review
    }
}

/// A plan and the words that describe it. Parse each linked note once per plan.
pub struct Review {
    pub plan: CopyPlan,
    pub shared_names: Vec<String>,
    pub show_requirements: bool,
    preview: std::sync::OnceLock<Vec<(String, Arc<str>)>>,
}

impl Review {
    /// Only an expanded review needs to share the output text with GPUI.
    pub fn files(&self) -> &[(String, Arc<str>)] {
        self.preview.get_or_init(|| {
            let plan = &self.plan;
            std::iter::once((&plan.relative, &plan.text))
                .chain(plan.shared.iter().map(|file| (&file.relative, &file.text)))
                .map(|(path, text)| (path.clone(), Arc::from(text.as_str())))
                .collect()
        })
    }

    fn of(plan: CopyPlan) -> Result<Self, String> {
        let shared_names = plan
            .shared
            .iter()
            .map(|p| {
                splat::content::Entry::parse(&p.relative, &p.text).map(|entry| entry.name.clone())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let shared: std::collections::HashSet<_> = shared_names.iter().collect();
        let show_requirements = plan.dependencies.iter().any(|name| !shared.contains(name));
        Ok(Self {
            plan,
            shared_names,
            show_requirements,
            preview: Default::default(),
        })
    }
}

struct SavedCopy {
    entry: splat::content::Entry,
    message: String,
    path: PathBuf,
    text: String,
    add_error: Option<String>,
    destination: String,
    availability: Availability,
}

impl SavedCopy {
    fn active_creature_campaign(&self) -> Option<Uuid> {
        let Availability::Active(owner) = self.availability else {
            return None;
        };
        (self.entry.kind == "creature").then_some(owner)
    }
}

enum Availability {
    Active(Uuid),
    OtherCampaign(String),
    Package,
    ChoiceFailed {
        campaign: Uuid,
        notes: Made,
        error: String,
    },
}

pub struct CopyDialog {
    initial_destination: Option<(bool, Uuid)>,
    source: Revised<CopySource>,
    destination: Option<(bool, Uuid)>,
    name: String,
    folder: String,
    stage: Stage,
    dependencies: Dependencies,
    inspected: Option<(OwnerKey, PathBuf, Loading<()>)>,
    pub review_files: bool,
    pub refresh: Option<PathBuf>,
    /// The open encounter draft, if a copied creature could join it now.
    pub draft: Option<String>,
    pub edit_copy: Option<splat::content::Entry>,
    focus_name: bool,
    not_used: bool,
    /// The saved notes and choice, with their name and destination: the Library keeps it as its result
    /// with Undo (`Library::copy_made`), taken as the dialog follows.
    pub made: Option<(Made, String, String)>,
}
impl CopyDialog {
    fn file(&self) -> SourceFile {
        SourceFile(
            self.source.root.clone(),
            self.source.entry.path.clone(),
            Some(self.source.entry.id),
        )
    }

    pub fn changed(&self) -> bool {
        self.saved().is_none()
            && (self.destination != self.initial_destination
                || self.name != self.source.entry.name
                || !self.folder.is_empty()
                || self.not_used)
    }

    fn inputs(&self) -> CopyDraft {
        self.with_source(self.source.text.clone())
    }

    fn with_source<T>(&self, text: T) -> CopyDraft<T> {
        CopyDraft {
            path: self.source.entry.path.clone(),
            text,
            root: self.source.root.clone(),
            campaign: self.source.campaign.as_ref().map(|c| c.id),
            destination: self.destination,
            name: self.name.clone(),
            folder: self.folder.clone(),
            not_used: self.not_used,
        }
    }

    fn restore(&mut self, draft: CopyDraft) {
        self.destination = draft.destination;
        self.name = draft.name;
        self.folder = draft.folder;
        self.not_used = draft.not_used;
        self.stage = Stage::Planning;
        self.focus_name = true;
    }

    pub fn prefer_package(&mut self, package: Uuid) {
        self.set_destination(Some((false, package)));
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        matches!(self.dependencies, Dependencies::Checking(_))
            || matches!(self.inspected, Some((_, _, Loading::Checking(_))))
    }

    pub fn new(source: CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Self {
        let dependencies = Dependencies::load(&source, campaigns, ctx);
        // Prefer the active campaign unless the entry is already there.
        let destination = campaigns
            .active_campaign()
            .filter(|active| source.campaign.as_ref().map(|c| c.id) != Some(active.id))
            .map(|active| (true, active.id));
        Self {
            initial_destination: destination,
            name: source.entry.name.clone(),
            destination,
            source: Revised::new(source),
            folder: String::new(),
            stage: Stage::Planning,
            dependencies,
            inspected: None,
            review_files: false,
            refresh: None,
            draft: None,
            edit_copy: None,
            focus_name: true,
            not_used: false,
            made: None,
        }
    }

    pub fn retry(&mut self, campaigns: &Campaigns, ctx: &StateContext) {
        if !matches!(self.stage, Stage::Saved(_)) {
            self.stage = Stage::Planning;
            self.inspected = None;
            self.dependencies = Dependencies::load(&self.source, campaigns, ctx);
        }
    }

    /// The menu distinguishes equal names. The writer uses the registered name.
    pub fn destinations(campaigns: &Campaigns) -> Vec<Destination> {
        campaigns
            .labeled_packages()
            .map(|(package, label)| Destination {
                id: package.id,
                campaign: false,
                path: package.path.clone(),
                label,
            })
            .chain(
                campaigns
                    .labeled_campaigns()
                    .map(|(campaign, label)| Destination {
                        id: campaign.id,
                        campaign: true,
                        path: campaign.path.clone(),
                        label,
                    }),
            )
            .collect()
    }

    pub fn selected<'a>(&self, destinations: &'a [Destination]) -> Option<&'a Destination> {
        destinations
            .iter()
            .find(|d| Some(d.key()) == self.destination)
    }

    /// Cache refusals too. A quiet frame must not re-read a whole destination.
    pub fn prepare(
        &mut self,
        destinations: &[Destination],
        ctx: &StateContext,
    ) -> Option<&'static str> {
        if matches!(self.stage, Stage::Saved(_)) {
            return None;
        }
        self.dependencies.poll();
        let catalogue = match &self.dependencies {
            Dependencies::Ready(catalogue) => &catalogue.source,
            Dependencies::Checking(_) => return Some("Checking content dependencies…"),
            Dependencies::Failed(_) => return None,
        };
        let Some(destination) = self.selected(destinations) else {
            self.stage = Stage::Planning;
            return Some("Choose a destination first.");
        };
        if self.inspected.as_ref().is_none_or(|(owner, path, _)| {
            *owner != destination.owner() || *path != destination.path
        }) {
            let path = destination.path.clone();
            let (private, id) = destination.key();
            #[cfg(any(test, feature = "test-support"))]
            INSPECTIONS.set(INSPECTIONS.get() + 1);
            let checking = ctx.background(move || check_destination(&path, id, private));
            self.inspected = Some((
                destination.owner(),
                destination.path.clone(),
                Loading::Checking(checking),
            ));
            self.stage = Stage::Planning;
        }
        if matches!(self.stage, Stage::Planning) {
            let (_, _, check) = self.inspected.as_mut()?;
            check.poll();
            let result = match check {
                Loading::Checking(_) => return Some("Checking the destination…"),
                Loading::Failed(error) => Err(error.clone()),
                Loading::Ready(()) => CopyPlan::review(
                    &self.source,
                    &destination.path,
                    destination.is_campaign().then_some(destination.id),
                    &self.name,
                    &self.folder,
                    catalogue,
                ),
            };
            self.stage = match result.and_then(Review::of) {
                Ok(review) => Stage::Ready(Arc::new(Revised::new(review))),
                Err(error) => Stage::Blocked(error),
            };
        }
        None
    }

    pub fn whole(&self, destination: &Destination) -> bool {
        !destination.is_campaign()
            && matches!(&self.dependencies,
            Dependencies::Ready(catalogue) if catalogue.whole.contains(&destination.id))
    }

    pub fn choice_block(
        &self,
        destinations: &[Destination],
        campaigns: &Campaigns,
    ) -> Option<&'static str> {
        let destination = self.selected(destinations)?;
        let Dependencies::Ready(catalogue) = &self.dependencies else {
            return None;
        };
        catalogue
            .whole
            .blocked(destination.owner(), self.used(), campaigns)
    }

    pub fn create(&mut self, approval: &Approval, campaigns: &Campaigns) {
        let (Stage::Ready(review), Dependencies::Ready(catalogue)) =
            (&self.stage, &self.dependencies)
        else {
            return;
        };
        if review.revision() != approval.review.revision() || approval.used != self.used() {
            return;
        }
        let destinations = Self::destinations(campaigns);
        if self.choice_block(&destinations, campaigns).is_some() {
            return;
        }
        let plan = &review.plan;
        let result = self
            .selected(&destinations)
            .ok_or_else(|| "Destination is no longer registered.".to_owned())
            .and_then(|d| {
                d.check()?;
                if d.path != plan.root {
                    return Err("Destination folder changed. Review the copy again.".into());
                }
                let ((entry, made), usage) =
                    catalogue
                        .whole
                        .create(d.owner(), approval.used, campaigns, || plan.save_act())?;
                Ok((d, entry, Made::new(made, &plan.root, campaigns), usage))
            });
        let (destination, entry, mut made, usage) = match result {
            Ok(saved) => saved,
            Err(error) => {
                self.stage = Stage::Blocked(error);
                return;
            }
        };
        let availability = match usage {
            EntryUse::Active(id, choice) => {
                if let Some(choice) = choice {
                    made = made.with_choice(choice);
                }
                Availability::Active(id)
            }
            EntryUse::ChoiceFailed(campaign, error) => Availability::ChoiceFailed {
                campaign,
                notes: made.clone(),
                error,
            },
            EntryUse::Elsewhere if destination.is_campaign() => {
                Availability::OtherCampaign(destination.label.clone())
            }
            EntryUse::Elsewhere => Availability::Package,
        };
        let folder = std::path::Path::new(&plan.relative)
            .parent()
            .filter(|p| !p.as_os_str().is_empty());
        // A folder label already distinguishes two campaigns or two packages. Include the
        // kind as well if a campaign and package share the same label.
        let mut place = if destinations.iter().any(|other| {
            other.is_campaign() != destination.is_campaign() && other.label == destination.label
        }) {
            destination.words()
        } else {
            destination.label.clone()
        };
        if let Some(folder) = folder {
            place.push_str(&format!("/{}", folder.display()));
        }
        let names = std::iter::once(entry.name.clone())
            .chain(review.shared_names.iter().cloned())
            .map(|name| format!("“{name}”"))
            .collect::<Vec<_>>()
            .join(", ");
        let saved = SavedCopy {
            path: plan.root.join(&plan.relative),
            text: plan.text.clone(),
            add_error: None,
            message: format!("Copied {names} to {place}."),
            destination: place.clone(),
            entry,
            availability,
        };
        self.refresh = Some(plan.root.clone());
        self.made = Some((made, saved.entry.name.clone(), place));
        self.stage = Stage::Saved(Box::new(saved));
    }

    /// The notes stand. Retry only the campaign write, for those exact files and owners.
    pub fn retry_choice(&mut self, campaigns: &Campaigns) {
        let destinations = Self::destinations(campaigns);
        let destination = self.selected(&destinations);
        let Stage::Saved(saved) = &mut self.stage else {
            return;
        };
        let Availability::ChoiceFailed {
            campaign,
            notes,
            error,
        } = &mut saved.availability
        else {
            return;
        };
        let result = (|| {
            let active = campaigns
                .active_campaign()
                .filter(|c| c.id == *campaign && notes.belongs_to(campaigns))
                .ok_or("The active campaign changed.")?;
            let package = destination
                .filter(|d| d.path.join(&saved.entry.path) == saved.path)
                .ok_or("The destination package changed.")?;
            package.check()?;
            notes
                .act()
                .file_state()
                .verify(splat_campaign::file_batch::Action::ChooseCopy)?;
            campaigns
                .choose_in_campaign(active.id, package.id, Some(saved.entry.id))
                .map(|choice| (active, choice))
        })();
        match result {
            Err(reason) => *error = reason,
            Ok((active, choice)) => {
                if let Availability::ChoiceFailed { notes, .. } =
                    std::mem::replace(&mut saved.availability, Availability::Active(active.id))
                {
                    self.made = Some((
                        notes.with_choice(choice),
                        saved.entry.name.clone(),
                        saved.destination.clone(),
                    ));
                }
                self.refresh = Some(active.path);
                saved.message.push_str(" Chosen for this campaign.");
            }
        }
    }
}

/// A campaign or a package that can receive a copy. The label is for display only.
pub struct Destination {
    id: Uuid,
    campaign: bool,
    pub path: PathBuf,
    label: String,
}

impl Destination {
    pub fn is_campaign(&self) -> bool {
        self.campaign
    }

    fn owner(&self) -> OwnerKey {
        if self.is_campaign() {
            OwnerKey::Campaign(self.id)
        } else {
            OwnerKey::Package(self.id)
        }
    }

    pub fn key(&self) -> (bool, Uuid) {
        (self.is_campaign(), self.id)
    }

    pub fn preview_path(&self, relative: &str) -> String {
        format!("Will create {}/{}", self.label, relative)
    }

    pub fn words(&self) -> String {
        let kind = if self.is_campaign() {
            "Campaign"
        } else {
            "Package"
        };
        format!("{kind} · {}", self.label)
    }

    fn check(&self) -> Result<(), String> {
        check_destination(&self.path, self.id, self.is_campaign())
    }
}

/// The dialog as data, for the GPUI dialog (`gui::pages::library::copy`).
impl CopyDialog {
    pub fn source_name(&self) -> &str {
        &self.source.entry.name
    }

    fn saved(&self) -> Option<&SavedCopy> {
        match &self.stage {
            Stage::Saved(saved) => Some(saved),
            _ => None,
        }
    }

    pub fn completed(&self) -> Option<(&str, Option<&std::path::Path>, Option<&str>)> {
        let saved = self.saved()?;
        Some((
            &saved.message,
            Some(&saved.path),
            saved.active_creature_campaign().and(self.draft.as_deref()),
        ))
    }

    pub fn other_campaign(&self) -> Option<&str> {
        match &self.saved()?.availability {
            Availability::OtherCampaign(name) => Some(name),
            _ => None,
        }
    }

    pub fn choice_error(&self) -> Option<&str> {
        match &self.saved()?.availability {
            Availability::ChoiceFailed { error, .. } => Some(error),
            _ => None,
        }
    }

    pub fn dependency_folder(&self) -> Option<&std::path::Path> {
        self.source
            .root
            .as_deref()
            .filter(|_| matches!(self.dependencies, Dependencies::Failed(_)))
    }

    pub fn error(&self) -> Option<&str> {
        match (&self.dependencies, &self.stage) {
            (Dependencies::Failed(error), _) | (_, Stage::Blocked(error)) => Some(error),
            _ => None,
        }
    }

    pub fn destination(&self) -> Option<(bool, Uuid)> {
        self.destination
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The `Adds the copy to this campaign’s package choices` box: ticked.
    pub fn used(&self) -> bool {
        !self.not_used
    }

    pub fn plan(&self) -> Option<&CopyPlan> {
        match &self.stage {
            Stage::Ready(review) => Some(&review.plan),
            _ => None,
        }
    }

    pub fn approval(&self) -> Option<Approval> {
        match &self.stage {
            Stage::Ready(review) => Some(Approval {
                review: review.clone(),
                used: self.used(),
            }),
            _ => None,
        }
    }

    /// Whether the name field asks for the keyboard, once.
    pub fn take_focus_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_name)
    }

    /// A new destination, name or folder: the plan is made again.
    pub fn set_destination(&mut self, destination: Option<(bool, Uuid)>) {
        if !matches!(self.stage, Stage::Saved(_)) && self.destination != destination {
            self.inspected = None;
            self.destination = destination;
            self.stage = Stage::Planning;
        }
    }

    pub fn set_name(&mut self, name: &str) {
        if !matches!(self.stage, Stage::Saved(_)) && self.name != name {
            self.name = name.to_owned();
            self.stage = Stage::Planning;
        }
    }

    pub fn set_folder(&mut self, folder: &str) {
        if !matches!(self.stage, Stage::Saved(_)) && self.folder != folder {
            self.folder = folder.to_owned();
            self.stage = Stage::Planning;
        }
    }

    pub fn toggle_used(&mut self) {
        if !matches!(self.stage, Stage::Saved(_)) {
            self.not_used = !self.not_used;
        }
    }

    /// Keep the source and select the name again. A new destination is an explicit choice.
    pub fn copy_another(&mut self, campaigns: &Campaigns, ctx: &StateContext) {
        self.destination = None;
        self.stage = Stage::Planning;
        self.focus_name = true;
        self.retry(campaigns, ctx);
    }

    pub fn edit_the_copy(&mut self) {
        if self.other_campaign().is_none() {
            self.edit_copy = self.saved().map(|saved| saved.entry.clone());
        }
    }

    pub fn add_error(&self) -> Option<&str> {
        self.saved()?.add_error.as_deref()
    }

    pub fn draft_creature(&mut self, campaigns: &Campaigns) -> Option<(Uuid, String, String)> {
        let destinations = Self::destinations(campaigns);
        let destination = self.selected(&destinations);
        let Stage::Saved(saved) = &mut self.stage else {
            return None;
        };
        let owner = saved.active_creature_campaign()?;
        if Some(owner) != campaigns.active_id() {
            saved.add_error =
                Some("The active campaign changed. Open the copy in its campaign.".to_owned());
            return None;
        }
        if !destination.is_some_and(|d| {
            d.path.join(&saved.entry.path) == saved.path
                && crate::library::saved_note_matches(&d.path, &saved.entry.path, &saved.text)
        }) {
            saved.add_error = Some(format!(
                "Could not add “{}”. Check {} and try again, or reload the Library.",
                saved.entry.name, saved.entry.path
            ));
            return None;
        }
        saved.add_error = None;
        Some((
            saved.entry.id,
            saved.entry.name.clone(),
            saved.destination.clone(),
        ))
    }
}

/// A campaign's own copy stands for its original. Other same-name matches are a choice
/// (`content::links::campaign_copies_first`).
pub fn same_name_warning(dialog: &CopyDialog) -> Option<String> {
    let (campaign, _) = dialog.destination?;
    let source = dialog.source.entry.name.trim().to_lowercase();
    name_taken_warning(&dialog.name, campaign, |lower| lower == source)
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
