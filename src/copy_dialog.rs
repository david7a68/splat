#![allow(deprecated)] // Old message functions; Wave 2 moves this file to `design::outcome`.
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{Catalogue, CopyPlan, CopySource, check_destination},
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

pub struct CopyDialog {
    source: CopySource,
    destination: Option<(bool, Uuid)>,
    name: String,
    folder: String,
    plan: Option<CopyPlan>,
    catalogue: Option<Arc<Catalogue>>,
    pending: Option<mpsc::Receiver<Result<Arc<Catalogue>, String>>>,
    error: Option<String>,
    completed: Option<String>,
    pub refresh: Option<PathBuf>,
    /// The open encounter draft, if a copied creature could join it now.
    pub draft: Option<String>,
    copied_creature: Option<Uuid>,
    copied_entry: Option<splat::content::Entry>,
    pub edit_copy: Option<splat::content::Entry>,
    focus_name: bool,
    not_used: bool,
    completed_path: Option<PathBuf>,
    /// The DM chose to add the copy to the open draft.
    pub add_to_draft: Option<Uuid>,
    /// What the last Create copy made, with the copy's name: the Library keeps it as its result
    /// with Undo (`Library::copy_made`), taken as the dialog follows.
    pub made: Option<(crate::content_workspace::Made, String)>,
}
impl CopyDialog {
    pub fn recover(
        open: &mut Option<Self>,
        drafts: &mut splat_content::recovery::Drafts,
        campaigns: &Campaigns,
        ctx: &StateContext,
    ) {
        if let Some(draft) = drafts.restore::<CopyDraft>("library-copy") {
            if open.is_some()
                || draft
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
                destination: draft.destination,
                name: draft.name,
                folder: draft.folder,
                not_used: draft.not_used,
                ..Self::new(source, campaigns, ctx)
            });
        }
        drafts.keep(
            "library-copy",
            open.as_ref()
                .filter(|d| d.completed.is_none())
                .map(|d| CopyDraft {
                    path: d.source.entry.path.clone(),
                    text: d.source.text.clone(),
                    root: d.source.root.clone(),
                    campaign: d.source.campaign.as_ref().map(|c| c.id),
                    destination: d.destination,
                    name: d.name.clone(),
                    folder: d.folder.clone(),
                    not_used: d.not_used,
                }),
        );
    }

    pub fn prefer_package(&mut self, package: Uuid) {
        self.destination = Some((false, package));
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn new(source: CopySource, campaigns: &Campaigns, ctx: &StateContext) -> Self {
        let modules = campaigns.modules().to_vec();
        let campaign = source.campaign.clone();
        let pending = ctx.background(move || Catalogue::load(&modules, campaign.as_ref()));
        Self {
            name: source.entry.name.clone(),
            // The likeliest place is the active campaign, unless the entry is already there.
            destination: campaigns
                .active_campaign()
                .filter(|active| source.campaign.as_ref().map(|c| c.id) != Some(active.id))
                .map(|active| (true, active.id)),
            source,
            folder: String::new(),
            plan: None,
            catalogue: None,
            pending: Some(pending),
            error: None,
            completed: None,
            refresh: None,
            draft: None,
            copied_creature: None,
            copied_entry: None,
            edit_copy: None,
            focus_name: true,
            not_used: false,
            completed_path: None,
            add_to_draft: None,
            made: None,
        }
    }

    /// A catalogue load that finished (both UIs, each frame the dialog shows).
    pub fn poll(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok(c) => self.catalogue = Some(c),
                        Err(e) => self.error = Some(e),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Content loading stopped. Close and retry.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// The menu distinguishes equal names. The writer uses the registered name.
    pub fn destinations(campaigns: &Campaigns) -> Vec<Destination> {
        campaigns
            .labeled_packages()
            .map(|(package, label)| Destination {
                id: package.id,
                package_name: Some(package.name.clone()),
                path: package.path.clone(),
                label,
            })
            .chain(
                campaigns
                    .labeled_campaigns()
                    .map(|(campaign, label)| Destination {
                        id: campaign.id,
                        package_name: None,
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

    /// The plan for the chosen destination, when none is made and nothing blocks it; why the
    /// copy waits, otherwise.
    pub fn prepare(&mut self, destinations: &[Destination]) -> Option<&'static str> {
        let Some(catalogue) = &self.catalogue else {
            return Some("Still checking content dependencies.");
        };
        let Some(destination) = self.selected(destinations) else {
            self.plan = None;
            return Some("Choose a destination first.");
        };
        if self.plan.is_none() {
            let result = destination.check().and_then(|_| {
                CopyPlan::prepare(
                    &self.source,
                    &destination.path,
                    destination.is_campaign().then_some(destination.id),
                    &self.name,
                    &self.folder,
                    catalogue,
                )
            });
            match result {
                Ok(plan) => {
                    self.plan = Some(plan);
                    self.error = None;
                }
                Err(error) => {
                    if error.contains("which is in this campaign only") {
                        match CopyPlan::prepare_sharing(
                            &self.source,
                            &destination.path,
                            &self.name,
                            &self.folder,
                            catalogue,
                        ) {
                            Ok(plan) => {
                                self.plan = Some(plan);
                                self.error = None;
                            }
                            Err(error) => self.error = Some(error),
                        }
                    } else {
                        self.error = Some(error);
                    }
                }
            }
        }
        None
    }

    /// Create copy (or Copy both): the plan is written, and the dialog says where.
    pub fn create(&mut self, destinations: &[Destination], campaigns: &Campaigns) {
        let Some(plan) = &self.plan else {
            return;
        };
        let mut made_out = None;
        let not_used = self.not_used;
        let selected = self.selected(destinations);
        let result = selected
            .ok_or_else(|| "Destination is no longer registered.".to_owned())
            .and_then(|d| {
                d.check()?;
                if d.path != plan.root {
                    return Err("Destination folder changed. Review the copy again.".into());
                }
                let files = plan.files()?;
                let entry = plan.save()?;
                // What the copy made, for its Undo in the Library: the notes, then the choice.
                let mut made = crate::content_workspace::Made::notes(files);
                if let Some(package_name) = &d.package_name
                    && !not_used
                    && let Some(campaign) = campaigns.active_campaign()
                {
                    let chosen = crate::content_workspace::choose_in_campaign(
                        &campaign,
                        d.id,
                        package_name,
                        Some(entry.id),
                    );
                    match chosen {
                        Ok(choice) => made = made.with_choice(choice),
                        Err(e) => {
                            // The copy stands: its Undo still takes it back.
                            made_out = Some((made, entry.name.clone()));
                            return Err(format!(
                                "Copy saved. Could not use it in this campaign: {e}"
                            ));
                        }
                    }
                }
                made_out = Some((made, entry.name.clone()));
                Ok(d.label.as_str())
            });
        if made_out.is_some() {
            self.made = made_out;
        }
        match result {
            Ok(destination_name) => {
                // A creature copied to the active campaign can join the open draft now. A copy
                // elsewhere is not one this draft can use.
                let to_active = self.destination.is_some_and(|(is_campaign, id)| {
                    (is_campaign && campaigns.active_campaign().is_some_and(|a| a.id == id))
                        || (!is_campaign && !self.not_used && campaigns.active_campaign().is_some())
                });
                self.copied_creature = splat::content::Entry::parse(&plan.relative, &plan.text)
                    .ok()
                    .filter(|entry| to_active && entry.kind == "creature")
                    .map(|entry| entry.id);
                self.copied_entry = splat::content::Entry::parse(&plan.relative, &plan.text).ok();
                self.completed = Some(if plan.shared.is_empty() {
                    format!("Copied to {destination_name} as {}.", self.name.trim())
                } else {
                    let names = plan
                        .shared
                        .iter()
                        .filter_map(|p| {
                            splat::content::Entry::parse(&p.relative, &p.text)
                                .ok()
                                .map(|e| e.name.clone())
                        })
                        .collect::<Vec<_>>()
                        .join(" and ");
                    let folder = std::path::Path::new(&plan.relative)
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map_or("the main folder".into(), |p| p.display().to_string());
                    format!(
                        "Copied {} and {names} to {destination_name}, in {folder}.",
                        self.name.trim()
                    )
                });
                self.completed_path = Some(plan.root.join(&plan.relative));
                self.refresh = Some(plan.root.clone());
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

/// A campaign or a package that can receive a copy. The label is for display only.
pub struct Destination {
    id: Uuid,
    package_name: Option<String>,
    pub path: PathBuf,
    pub label: String,
}

impl Destination {
    pub fn is_campaign(&self) -> bool {
        self.package_name.is_none()
    }

    pub fn key(&self) -> (bool, Uuid) {
        (self.is_campaign(), self.id)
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

    /// The result after Create copy, its file, and whether `Add to <draft>` is offered.
    pub fn completed(&self) -> Option<(&str, Option<&std::path::Path>, Option<&str>)> {
        let message = self.completed.as_deref()?;
        Some((
            message,
            self.completed_path.as_deref(),
            self.copied_creature.and(self.draft.as_deref()),
        ))
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// The error, and whether it is a warning (a copy that needs an entry of this campaign
    /// only waits for the DM).
    pub fn error(&self) -> Option<(&str, bool)> {
        self.error
            .as_deref()
            .map(|error| (error, error.contains("which is in this campaign only")))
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
        self.plan.as_ref()
    }

    /// Whether the name field asks for the keyboard, once.
    pub fn take_focus_name(&mut self) -> bool {
        std::mem::take(&mut self.focus_name)
    }

    /// A new destination, name or folder: the plan is made again.
    pub fn set_destination(&mut self, destination: Option<(bool, Uuid)>) {
        if self.destination != destination {
            self.destination = destination;
            self.plan = None;
            self.error = None;
        }
    }

    pub fn set_name(&mut self, name: &str) {
        if self.name != name {
            self.name = name.to_owned();
            self.plan = None;
            self.error = None;
        }
    }

    pub fn set_folder(&mut self, folder: &str) {
        if self.folder != folder {
            self.folder = folder.to_owned();
            self.plan = None;
            self.error = None;
        }
    }

    pub fn toggle_used(&mut self) {
        self.not_used = !self.not_used;
    }

    /// Copy another: back to the form.
    pub fn copy_another(&mut self) {
        self.completed = None;
        self.plan = None;
    }

    /// Edit the copy: it opens in the Library as the dialog closes.
    pub fn edit_the_copy(&mut self) {
        self.edit_copy = self.copied_entry.clone();
    }

    /// Add to <draft>: the copied creature joins the open encounter draft as the dialog closes.
    pub fn add_copy_to_draft(&mut self) {
        self.add_to_draft = self.copied_creature;
    }
}

/// The warning a copy that keeps its source's name gets before it is made: a link by that name
/// then finds both entries, and asks which one it means. `None` for a copy with its own name.
pub fn same_name_warning(dialog: &CopyDialog) -> Option<String> {
    let source = dialog.source.entry.name.trim().to_lowercase();
    name_taken_warning(&dialog.name, "copy", |lower| lower == source)
}

/// The one rule for a new entry's name, before it is made: when `taken` says an entry the campaign
/// can use has that name (given in lower case), a link by that name then finds both entries, and
/// asks which one it means. `what` names the new entry (`copy`, `creature`). `None` for a name of
/// its own. Copy to campaign and the encounter's creature form both ask it.
pub fn name_taken_warning(
    name: &str,
    what: &str,
    taken: impl FnOnce(&str) -> bool,
) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && taken(&name.to_lowercase())).then(|| {
        format!(
            "Another entry has the name “{name}”. Where a campaign uses both entries, a link to “{name}” asks which one it means. Give the {what} its own name to keep links as they are."
        )
    })
}
