#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, CopyPlan, CopySource, EntryUse, Made, check_destination},
    design::memo::Revised,
    library::OwnerKey,
};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
};
use uuid::Uuid;

/// Only the inputs survive. The dependency check and copy plan must use the
/// current catalogue and compare the source against the original bytes.
#[derive(serde::Serialize, serde::Deserialize)]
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

/// Editing a field changes the plan, never the outcome of loading the catalogue.
enum Dependencies {
    Checking(mpsc::Receiver<Result<CopyCatalogue, String>>),
    Ready(CopyCatalogue),
    Failed(String),
}

struct CopyCatalogue {
    source: Arc<Catalogue>,
    whole: crate::content_workspace::WholePackages,
}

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
}

impl Review {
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
        })
    }
}

struct SavedCopy {
    entry: splat::content::Entry,
    message: String,
    path: PathBuf,
    destination: String,
    availability: Availability,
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
    draft_editor: splat_content::recovery::Editor,
    source: CopySource,
    destination: Option<(bool, Uuid)>,
    name: String,
    folder: String,
    stage: Stage,
    dependencies: Dependencies,
    pub refresh: Option<PathBuf>,
    /// The open encounter draft, if a copied creature could join it now.
    pub draft: Option<String>,
    pub edit_copy: Option<splat::content::Entry>,
    focus_name: bool,
    not_used: bool,
    /// The DM chose to add the copy to the open draft.
    pub add_to_draft: Option<Uuid>,
    /// The saved notes and choice, with their name and destination: the Library keeps it as its result
    /// with Undo (`Library::copy_made`), taken as the dialog follows.
    pub made: Option<(Made, String, String)>,
}
impl CopyDialog {
    pub fn recover(
        open: &mut Option<Self>,
        drafts: &mut splat_content::recovery::Drafts,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) {
        use splat_content::recovery::Kind;
        if let Some(dialog) = open {
            let (copy, waiting) =
                drafts.claim::<CopyDraft>(&dialog.draft_editor, Kind::LIBRARY_COPY);
            if waiting.is_some() {
                return;
            }
            copy.changes(drafts, !matches!(dialog.stage, Stage::Saved(_)), || {
                CopyDraft {
                    path: dialog.source.entry.path.clone(),
                    text: dialog.source.text.clone(),
                    root: dialog.source.root.clone(),
                    campaign: dialog.source.campaign.as_ref().map(|c| c.id),
                    destination: dialog.destination,
                    name: dialog.name.clone(),
                    folder: dialog.folder.clone(),
                    not_used: dialog.not_used,
                }
            });
            return;
        }
        let editor = Default::default();
        let (copy, Some(draft)) = drafts.claim::<CopyDraft>(&editor, Kind::LIBRARY_COPY) else {
            return;
        };
        if draft
            .campaign
            .is_some_and(|id| campaigns.active_id() != Some(id))
        {
            return;
        }
        let Ok(entry) = splat::content::Entry::parse(&draft.path, &draft.text) else {
            return;
        };
        let source = CopySource {
            entry,
            text: draft.text,
            root: draft.root,
            campaign: draft.campaign.and_then(|_| campaigns.active_campaign()),
        };
        *open = Some(Self {
            draft_editor: editor,
            destination: draft.destination,
            name: draft.name,
            folder: draft.folder,
            not_used: draft.not_used,
            ..Self::new(source, campaigns, ctx)
        });
        copy.unchanged(drafts);
    }

    pub fn dismiss(&self, drafts: &mut splat_content::recovery::Drafts) {
        if let Some(copy) = drafts.open(
            &self.draft_editor,
            splat_content::recovery::Kind::LIBRARY_COPY,
        ) {
            copy.resolved(drafts);
        }
    }

    pub fn prefer_package(&mut self, package: Uuid) {
        self.set_destination(Some((false, package)));
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        matches!(self.dependencies, Dependencies::Checking(_))
    }

    pub fn new(source: CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Self {
        let dependencies = Dependencies::load(&source, campaigns, ctx);
        Self {
            draft_editor: Default::default(),
            name: source.entry.name.clone(),
            // The likeliest place is the active campaign, unless the entry is already there.
            destination: campaigns
                .active_campaign()
                .filter(|active| source.campaign.as_ref().map(|c| c.id) != Some(active.id))
                .map(|active| (true, active.id)),
            source,
            folder: String::new(),
            stage: Stage::Planning,
            dependencies,
            refresh: None,
            draft: None,
            edit_copy: None,
            focus_name: true,
            not_used: false,
            add_to_draft: None,
            made: None,
        }
    }

    pub fn poll(&mut self) {
        if let Dependencies::Checking(rx) = &self.dependencies {
            self.dependencies = match rx.try_recv() {
                Ok(Ok(catalogue)) => Dependencies::Ready(catalogue),
                Ok(Err(error)) => Dependencies::Failed(error),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Dependencies::Failed("Content loading stopped.".into())
                }
                Err(mpsc::TryRecvError::Empty) => return,
            };
        }
    }

    pub fn retry(&mut self, campaigns: &Campaigns, ctx: &StateContext) {
        if !matches!(self.stage, Stage::Saved(_)) {
            self.stage = Stage::Planning;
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
    pub fn prepare(&mut self, destinations: &[Destination]) -> Option<&'static str> {
        if matches!(self.stage, Stage::Saved(_)) {
            return None;
        }
        let catalogue = match &self.dependencies {
            Dependencies::Ready(catalogue) => &catalogue.source,
            Dependencies::Checking(_) => return Some("Checking content dependencies…"),
            Dependencies::Failed(_) => return None,
        };
        let Some(destination) = self.selected(destinations) else {
            self.stage = Stage::Planning;
            return Some("Choose a destination first.");
        };
        if matches!(self.stage, Stage::Planning) {
            let result = destination.check().and_then(|_| {
                CopyPlan::review(
                    &self.source,
                    &destination.path,
                    destination.is_campaign().then_some(destination.id),
                    &self.name,
                    &self.folder,
                    catalogue,
                )
            });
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
                .verify(|path| format!("{} changed since the copy was saved.", path.display()))?;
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

    fn copied_creature(&self) -> Option<Uuid> {
        let saved = self.saved()?;
        (matches!(saved.availability, Availability::Active(_)) && saved.entry.kind == "creature")
            .then_some(saved.entry.id)
    }

    pub fn completed(&self) -> Option<(&str, Option<&std::path::Path>, Option<&str>)> {
        let saved = self.saved()?;
        Some((
            &saved.message,
            Some(&saved.path),
            self.copied_creature().and(self.draft.as_deref()),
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

    pub fn add_copy_to_draft(&mut self, active: Option<Uuid>) {
        if let Some(saved) = self.saved()
            && matches!(saved.availability, Availability::Active(id) if Some(id) == active)
        {
            self.add_to_draft = self.copied_creature();
        }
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
