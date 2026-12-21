pub use crate::content_workspace::repair_problem;
use crate::state_context::StateContext;
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, Closure, EntryRef, PackageSelection, PackageUsers, Selection,
    },
    design,
    library::note_path,
    persistence::{Campaign, Module},
};
use splat::character::campaign_package::{self, Applied, Outcome, Proposal, Undone};
use splat::content::{Folder, uses::UseTarget};
use splat_content_ui::file_batch::{Action as FileAction, FileState};
use std::{
    collections::BTreeSet,
    fs,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;
const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
type Reading = Result<Arc<Folder>, String>;
#[derive(Default)]
struct Uses {
    files: Option<Arc<Folder>>,
    members: std::collections::HashMap<Uuid, Arc<[UseTarget]>>,
    pending: Option<(std::path::PathBuf, mpsc::Receiver<Reading>)>,
    stale: bool,
    answers: std::sync::Mutex<Vec<(EntryRef, u64, Arc<Usage>)>>,
}
#[derive(Default, Debug)]
pub struct Usage {
    pub open: Vec<(Uuid, String)>,
    pub words: Option<String>,
    pub warning: Option<String>,
}

impl Usage {
    fn new(users: PackageUsers) -> Self {
        let open = users
            .notes
            .iter()
            .filter_map(|(id, name)| Some(((*id)?, name.clone())))
            .collect();
        let describe = |now| {
            let mut parts = Vec::new();
            let mut names = users
                .notes
                .iter()
                .take(3)
                .map(|(_, n)| n.clone())
                .collect::<Vec<_>>();
            if users.notes.len() > 3 {
                names.push(format!("{} more", users.notes.len() - 3));
            }
            if !names.is_empty() {
                let who = design::and_list(&names.iter().map(String::as_str).collect::<Vec<_>>());
                let verb = if users.notes.len() == 1 {
                    "uses"
                } else {
                    "use"
                };
                parts.push(if now {
                    format!("{who} now {verb} entries Splat cannot find.")
                } else {
                    format!("{who} {verb} its entries.")
                });
            }
            if let Some(path) = users.unknown.first() {
                parts.push(format!("Splat cannot read what {path} needs."));
            }
            if users.partial {
                parts.push(
                    "Splat cannot see all its entries. Other notes may use them too.".to_string(),
                );
            }
            (!parts.is_empty()).then(|| parts.join(" "))
        };
        Self {
            open,
            words: describe(false),
            warning: describe(true),
        }
    }
}

impl Uses {
    fn of(&self, selection: &PackageSelection, catalogue: &Catalogue) -> Arc<Usage> {
        let generation = self.files.as_ref().map_or(0, |files| files.generation());
        let mut answers = self
            .answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, _, users)) = answers
            .iter()
            .find(|(asked, made, _)| asked == &selection.package && *made == generation)
        {
            return users.clone();
        }
        let known = selection
            .package
            .id
            .and_then(|id| self.members.get(&id))
            .map(|members| &**members);
        let users = selection.campaign_users(catalogue, self.files.as_deref(), known);
        let users = Arc::new(Usage::new(users));
        answers.retain(|(asked, made, _)| asked != &selection.package && *made == generation);
        answers.push((selection.package.clone(), generation, users.clone()));
        users
    }

    fn loaded(&mut self, snapshot: &Snapshot) {
        self.files = snapshot.catalogue.campaign_files.clone();
        self.pending = None;
        self.stale = false;
        self.answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        for (id, members) in &snapshot.members {
            self.members.insert(*id, members.clone());
        }
    }

    fn follow(&mut self, ctx: &StateContext, campaign: &Campaign) {
        if let Some((root, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(read) => {
                    if *root == campaign.path
                        && let Ok(files) = read
                    {
                        self.files = Some(files);
                    }
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.stale && self.pending.is_none() {
            self.stale = false;
            let root = campaign.path.clone();
            let pending = ctx.background(move || splat::content::read_folder(&root));
            self.pending = Some((campaign.path.clone(), pending));
        }
    }
}

pub struct Snapshot {
    document: recovery::Document,
    moved: std::collections::HashMap<Uuid, Module>,
    conflicting_choices: Option<Arc<Vec<PackageSelection>>>,
    catalogue: Arc<Catalogue>,
    closure: Closure,
    dependencies: crate::content_workspace::Dependencies,
    needed: Needed,
    counted: Counted,
    subtitles: std::collections::HashMap<Uuid, String>,
    issues: Option<Vec<String>>,
    entry_ids: Option<KeptIds>,
    entry_words: std::collections::HashMap<Uuid, splat_content::matching::LiteralIndex>,
    members: Vec<(Uuid, Arc<[UseTarget]>)>,
}

impl Snapshot {
    fn label(&self, module: Uuid) -> String {
        self.catalogue.package_label(module)
    }

    fn entry_owner(&self, entry: &crate::content_workspace::IndexedEntry) -> String {
        if entry.private {
            "Campaign".to_owned()
        } else {
            self.label(entry.owner)
        }
    }

    fn new(document: CampaignDocument, catalogue: Arc<Catalogue>) -> Self {
        let entry_words = catalogue
            .modules
            .iter()
            .map(|package| (package.id, entry_words(&catalogue, package)))
            .collect();
        let members = document
            .selections
            .iter()
            .filter_map(|selection| {
                let whole = PackageSelection {
                    selection: Selection::All,
                    ..selection.clone()
                };
                Some((selection.package.id?, whole.targets(&catalogue)?))
            })
            .collect();
        let document = recovery::Document::new(document, &catalogue);
        let mut snapshot = Self {
            conflicting_choices: None,
            moved: Default::default(),
            members,
            closure: Closure::default(),
            dependencies: crate::content_workspace::Dependencies::new(&catalogue),
            needed: Needed::default(),
            counted: Counted::default(),
            subtitles: crate::library::catalogue_subtitles(&catalogue),
            catalogue,
            issues: None,
            entry_ids: None,
            entry_words,
            document,
        };
        snapshot.refresh();
        snapshot
    }

    fn refresh(&mut self) {
        if self.document.recount {
            self.close(
                self.catalogue
                    .closure(&self.document.ordered(), self.document.campaign.id),
            );
        }
    }

    fn close(&mut self, mut closure: Closure) {
        self.dependencies.reset(&closure, &self.catalogue);
        for id in closure.required.keys().copied().collect::<Vec<_>>() {
            Self::distinct_reasons(&self.catalogue, &mut closure, &id);
        }
        self.needed = Needed::new(&self.catalogue, &closure);
        self.counted = Counted::new(&self.catalogue, &closure);
        self.closure = closure;
        self.document.recount = false;
        self.issues = None;
    }

    fn distinct_reasons(catalogue: &Catalogue, closure: &mut Closure, id: &Uuid) {
        let Some(reasons) = closure.required.get_mut(id) else {
            return;
        };
        let Some(users) = closure.users.get(id).filter(|users| users.len() > 1) else {
            return;
        };
        let mut groups = std::collections::HashMap::<_, Vec<_>>::new();
        for user in users {
            let name = catalogue.entries[user].entry.name.as_str();
            groups.entry(name).or_default().push(user);
        }
        for (name, group) in groups {
            if group.len() > 1 {
                reasons.remove(name);
                let labels = CampaignContent::user_labels(catalogue, group.into_iter());
                reasons.extend(labels.into_iter().map(|(_, label)| label));
            }
        }
    }

    fn tick(&mut self, id: Uuid, checked: bool) {
        let changes = self
            .dependencies
            .tick(&self.catalogue, &mut self.closure, id, checked);
        for (id, was_direct, was_required) in changes {
            let entry = &self.catalogue.entries[&id];
            let required = self.closure.required.contains_key(&id);
            if required {
                Self::distinct_reasons(&self.catalogue, &mut self.closure, &id);
            }
            if required != was_required {
                self.needed.set(id, required, &entry.entry.name);
            }
            if self.catalogue.selectable(id)
                && let Some(counts) = self.counted.packages.get_mut(&entry.owner)
            {
                let ticked = usize::from(required || self.closure.direct.contains(&id));
                let before = usize::from(was_required || was_direct);
                counts.required =
                    counts.required + usize::from(required) - usize::from(was_required);
                counts.ticked = counts.ticked + ticked - before;
                self.counted.chosen = self.counted.chosen + ticked - before;
            }
        }
        self.issues = None;
    }
}
#[derive(Default)]
struct Counted {
    chosen: usize,
    affected: Vec<(Uuid, String)>,
    packages: std::collections::HashMap<Uuid, PackageCounts>,
}
#[derive(Default)]
struct PackageCounts {
    total: usize,
    required: usize,
    ticked: usize,
}

impl Counted {
    fn new(catalogue: &Catalogue, closure: &Closure) -> Self {
        let affected = catalogue
            .entries
            .values()
            .filter(|entry| entry.private && entry.entry.kind == "encounter")
            .filter(|entry| {
                matches!(splat::content::required_references(&entry.entry),
                    splat::content::Requirements::Known(references)
                        if references.iter().any(|r| catalogue.resolve(r).is_err()))
            })
            .map(|entry| (entry.entry.id, entry.entry.name.clone()))
            .collect();
        let packages: std::collections::HashMap<_, _> = catalogue
            .modules
            .iter()
            .filter(|module| !module.private)
            .map(|module| {
                let mut counts = PackageCounts::default();
                for id in module
                    .entries
                    .iter()
                    .filter(|id| catalogue.selectable(**id))
                {
                    counts.total += 1;
                    if closure.direct.contains(id) {
                        counts.ticked += 1;
                    } else if closure.required.contains_key(id) {
                        counts.required += 1;
                        counts.ticked += 1;
                    }
                }
                (module.id, counts)
            })
            .collect();
        let chosen = packages.values().map(|counts| counts.ticked).sum();
        Self {
            affected,
            packages,
            chosen,
        }
    }
}
#[derive(Default)]
struct Needed {
    ids: Vec<Uuid>,
    positions: std::collections::HashMap<Uuid, usize>,
    names: splat_content::matching::NameList,
    kept: Option<(String, Arc<Vec<Uuid>>)>,
}

impl Needed {
    fn new(catalogue: &Catalogue, closure: &Closure) -> Self {
        let ids: Vec<Uuid> = closure.required.keys().copied().collect();
        let names = splat_content::matching::NameList::new(
            ids.iter()
                .map(|id| catalogue.entries[id].entry.name.as_str()),
        );
        Self {
            positions: ids.iter().enumerate().map(|(at, id)| (*id, at)).collect(),
            ids,
            names,
            kept: None,
        }
    }

    fn set(&mut self, id: Uuid, required: bool, name: &str) {
        let at = *self.positions.entry(id).or_insert_with(|| {
            self.ids.push(id);
            self.ids.len() - 1
        });
        self.names.rename(at, if required { name } else { "" });
        self.kept = None;
    }

    fn holding(
        &mut self,
        words: String,
        catalogue: &Catalogue,
        closure: &Closure,
    ) -> Arc<Vec<Uuid>> {
        if let Some((kept, shown)) = &self.kept
            && *kept == words
        {
            return shown.clone();
        }
        let mut ids: Vec<_> = if words.is_empty() {
            closure.required.keys().copied().collect()
        } else {
            let found = self.names.holding(&words);
            (0..found.len())
                .filter_map(|at| Some(self.ids[found.at(at)?]))
                .collect()
        };
        ids.sort_by_cached_key(|id| (catalogue.entries[id].entry.name.to_lowercase(), *id));
        let shown = Arc::new(ids);
        self.kept = Some((words, shown.clone()));
        shown
    }
}

fn entry_words(
    catalogue: &Catalogue,
    package: &crate::content_workspace::ModuleIndex,
) -> splat_content::matching::LiteralIndex {
    splat_content::matching::LiteralIndex::new(package.entries.len(), |at, add| {
        if let Some(entry) = catalogue.entries.get(&package.entries[at]) {
            add(&entry.entry.name.to_lowercase());
        }
    })
}
type KeptIds = ((Uuid, String), std::sync::Arc<Vec<Uuid>>);

impl Snapshot {
    fn issue_lines(&mut self, campaign: Uuid) -> &[String] {
        let (catalogue, closure) = (&self.catalogue, &self.closure);
        self.issues.get_or_insert_with(|| {
            let flags = catalogue
                .entries
                .get(&campaign)
                .map(|entry| entry.entry.flags.as_slice())
                .unwrap_or_default();
            issue_errors(catalogue, closure, flags)
                .into_iter()
                .cloned()
                .collect()
        })
    }
}

pub struct Repair {
    path: String,
    baseline: crate::design::memo::Revised<String>,
    draft: crate::design::text_draft::TextDraft,
    same: crate::design::text_draft::KeptCompare,
    refusal: Option<String>,
    error_line: Option<usize>,
    failure: Option<String>,
}

impl Repair {
    fn new(path: String, text: String, campaign: &Campaign) -> Self {
        let mut repair = Self {
            path,
            baseline: crate::design::memo::Revised::new(text.clone()),
            draft: crate::design::text_draft::TextDraft::new(text),
            same: crate::design::text_draft::KeptCompare::default(),
            refusal: None,
            error_line: None,
            failure: None,
        };
        repair.check(campaign);
        repair
    }

    fn ready(&self) -> bool {
        self.dirty() && self.refusal.is_none()
    }

    fn check(&mut self, campaign: &Campaign) {
        (self.refusal, self.error_line) =
            crate::world::repair::refusal(campaign, &self.path, &self.draft);
    }

    fn dirty(&self) -> bool {
        !self
            .draft
            .same_as(self.baseline.revision(), &self.baseline, &self.same)
    }

    fn save(&mut self, campaign: &Campaign) -> bool {
        let (refusal, line) = crate::world::repair::refusal(campaign, &self.path, &self.draft);
        if refusal.is_some() {
            (self.refusal, self.error_line) = (refusal, line);
            self.failure = None;
            return false;
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "the campaign content editor owns this entry draft"
        )]
        let result = splat_content_ui::file_act::save_entry(
            &campaign.path,
            &self.path,
            Some(&self.baseline),
            &self.draft,
        );
        match result {
            Ok(_) => {
                self.baseline = crate::design::memo::Revised::new(self.draft.as_str().to_owned());
                self.failure = None;
                true
            }
            Err(reason) => {
                self.failure = Some(reason);
                false
            }
        }
    }
}
type Loaded = (Vec<Repair>, Result<Snapshot, String>);
struct Checked {
    change: FinishedAct,
    proposals: Result<Vec<Proposal>, String>,
}
enum FinishedAct {
    Review,
    Applied(Result<Applied, String>),
    Undone(Applied, Undone),
}

impl Checked {
    fn review(proposals: Result<Vec<Proposal>, String>) -> Self {
        Self {
            change: FinishedAct::Review,
            proposals,
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    fn applied(result: Result<Applied, String>) -> Self {
        Self {
            change: FinishedAct::Applied(result),
            proposals: Ok(Vec::new()),
        }
    }
}
enum Act {
    Apply(Vec<Proposal>),
    Undo(Applied),
}
#[derive(Default)]
struct Reconcile {
    campaign: Option<Uuid>,
    checked_at: Option<Instant>,
    pending: Option<PendingCheck>,
    latest: LastCheck,
    declined: BTreeSet<String>,
}
#[derive(Default)]
enum LastCheck {
    #[default]
    Empty,
    Failed(String),
    Changes(Changes),
}
struct Changes {
    proposals: Vec<Proposal>,
    available: usize,
    rows: Option<std::sync::Arc<view::ReviewRows>>,
}
struct PendingCheck {
    receiver: mpsc::Receiver<Checked>,
    writing: bool,
}
#[cfg(any(test, feature = "test-support"))]
impl Reconcile {
    fn begin(&mut self, writing: bool) -> mpsc::Sender<Checked> {
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(PendingCheck { receiver, writing });
        sender
    }
}
const MISSING_CAMPAIGN: &str = "Campaign.md is missing";

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}
#[derive(Default)]
pub struct CampaignContent {
    draft_editor: splat_content::recovery::Editor,
    repair_checkpoint: Vec<design::text_draft::DraftKey>,
    review_checkpoint: BTreeSet<String>,
    pub acts: design::Acts<Self>,
    pub user_pages: HashMap<usize, usize>,
    pub removed: Option<Arc<Usage>>,
    pub answer: Option<String>,
    checks: HashMap<String, Box<dyn Fn() -> bool>>,
    undo_apply: Option<Applied>,
    change: Option<PackageChange>,
    reconcile: Reconcile,
    active: Option<Campaign>,
    pending: Option<mpsc::Receiver<Loaded>>,
    snapshot: Option<Snapshot>,
    saved_selections: Arc<Vec<PackageSelection>>,
    module: Option<Uuid>,
    dependencies: bool,
    search: String,
    pub open_lookup: Option<Uuid>,
    pub choices_written: bool,
    error: Option<String>,
    disabled_selections: Arc<std::collections::BTreeMap<Uuid, Selection>>,
    refresh_pending: bool,
    uses: Uses,
    repairs: Vec<Repair>,
}
use crate::content_workspace::ManifestWrite;
use std::collections::HashMap;
type PackageChange = Box<dyn FnOnce(&mut Campaigns) -> Result<std::path::PathBuf, String>>;

pub struct Missing {
    pub index: usize,
    pub words: String,
    pub users: Arc<Usage>,
    pub reference: String,
    pub suggested: Option<(&'static str, std::path::PathBuf)>,
    pub parent: Option<std::path::PathBuf>,
}

fn find_package_folder(
    reference: &EntryRef,
    name: Option<&str>,
    folder: &std::path::Path,
) -> Result<Module, String> {
    let module = crate::library::local_module(folder)?;
    let matches = if let Some(id) = reference.id {
        id == module.id
    } else {
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None)?;
        catalogue.resolve_ref(reference).ok() == Some(module.id)
    };
    if !matches {
        let picked = folder.file_name().map_or_else(
            || folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        return Err(format!(
            "The folder {picked}/ holds a different package. Choose the folder that holds {}.",
            name.unwrap_or("this package")
        ));
    }
    Ok(module)
}

fn relocated_package(module: &Module, registered: &[Module]) -> Option<Module> {
    let parents: BTreeSet<_> = std::iter::once(module)
        .chain(registered)
        .filter_map(|module| module.path.parent())
        .collect();
    let mut found = std::collections::BTreeMap::new();
    for parent in parents {
        for folder in fs::read_dir(parent).ok().into_iter().flatten().flatten() {
            if folder.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if let Ok(candidate) = crate::library::local_module(&folder.path())
                && candidate.id == module.id
                && candidate.path != module.path
            {
                found.insert(candidate.path.clone(), candidate);
            }
        }
    }
    (found.len() == 1).then(|| found.into_values().next().unwrap())
}

fn package_count(ticked: usize, required: usize, total: usize, whole: bool) -> String {
    if whole || ticked == 0 {
        let choice = if whole { "All chosen" } else { "None chosen" };
        return match (whole, total) {
            (true, 0) => "Future additions included".into(),
            (false, 0) => choice.into(),
            _ => format!("{choice} · {}", design::count(total, "entry", "entries")),
        };
    }
    let mut detail = design::outcome::chosen_count(ticked.saturating_sub(required), total, "");
    if required > 0 {
        detail.push_str(&format!(
            " · {}",
            design::count(required, "required", "required")
        ));
    }
    detail
}

fn manifest_on_disk(module: &Module, path: &str, problem: &str) -> bool {
    problem != crate::content_workspace::DELETED_MANIFEST && module.path.join(path).exists()
}

fn manifest_mark(on_disk: bool) -> (design::Tone, &'static str) {
    let words = if on_disk {
        "Manifest cannot be read"
    } else {
        "Manifest deleted"
    };
    (
        crate::content_workspace::manifest_fault_tone(on_disk),
        words,
    )
}

fn folder_words(path: &std::path::Path) -> String {
    path.parent()
        .and_then(|parent| parent.file_name())
        .map_or_else(
            || path.display().to_string(),
            |parent| {
                format!(
                    "{}/{}",
                    parent.to_string_lossy(),
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            },
        )
}

impl CampaignContent {
    pub fn apply_package_change(
        &mut self,
        campaigns: &mut Campaigns,
    ) -> Option<std::path::PathBuf> {
        match self.change.take()?(campaigns) {
            Ok(path) => {
                self.refresh_pending = true;
                self.answer = None;
                Some(path)
            }
            Err(error) => {
                self.answer = Some(error);
                None
            }
        }
    }

    fn clear_choices(&mut self) {
        if let Some(s) = &self.snapshot {
            for module in &s.catalogue.modules {
                self.acts.changed(module.id);
            }
        }
    }

    fn wrote_choices(&mut self) {
        self.clear_choices();
        self.reconcile.checked_at = None;
        self.choices_written = true;
        self.answer = None;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.reconcile.pending.is_some()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn reading_packages(&self, campaigns: &Campaigns) -> bool {
        (self.loading() || self.uses.pending.is_some())
            && self.active.as_ref().is_some_and(|open| {
                campaigns
                    .active_campaign()
                    .is_some_and(|active| open.id == active.id && open.path == active.path)
            })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_initial_load(&mut self) {
        self.snapshot = None;
        self.pending = Some(mpsc::channel().1);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_packages(&mut self) {
        if let Some(load) = &mut self.pending {
            crate::state_context::wait_for_answer(load);
        }
        if let Some((_, uses)) = &mut self.uses.pending {
            crate::state_context::wait_for_answer(uses);
        }
    }

    pub fn selections_changed(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.document.changed())
    }

    pub fn selection_draft(&self) -> Option<Uuid> {
        self.active
            .as_ref()
            .filter(|_| self.selections_changed())
            .map(|campaign| campaign.id)
    }

    pub fn dirty_repairs(&self) -> impl Iterator<Item = &str> {
        self.repairs
            .iter()
            .filter(|repair| repair.dirty())
            .map(|repair| repair.path.as_str())
    }

    pub fn dirty(&self) -> bool {
        self.dirty_repairs().next().is_some() || self.selections_changed()
    }

    pub fn context(&self) -> String {
        self.snapshot.as_ref().map_or_else(String::new, |snapshot| {
            let count = if snapshot.counted.chosen == 0 {
                "0 package entries".to_owned()
            } else {
                design::count(snapshot.counted.chosen, "package entry", "package entries")
            };
            if self.selections_changed() {
                format!("{count} after saving")
            } else {
                format!("{count} available")
            }
        })
    }

    pub fn tick(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> bool {
        let id = campaigns.active_id();
        if self.active.as_ref().is_some_and(|c| Some(c.id) != id) {
            self.acts.clear();
            self.checks.clear();
            self.answer = None;
        }
        if !self.applying() && self.reconcile.campaign != id {
            self.reconcile.pending = None;
            self.set_check_owner(id);
        }
        if let Some(applied) = self.undo_apply.take()
            && let Some(active) = campaigns.active_campaign()
        {
            self.start_check(ctx, campaigns, active, Some(Act::Undo(applied)));
        }
        let active = campaigns.active_campaign();
        let applied = self.finish_check(active.as_ref().map(|campaign| campaign.id));
        if !cfg!(any(test, feature = "test-support"))
            && let Some(active) = active
            && self.check_due(active.id)
        {
            self.start_check(ctx, campaigns, active, None);
        }
        applied
    }

    fn set_check_owner(&mut self, owner: Option<Uuid>) {
        if self.reconcile.campaign != owner {
            self.reconcile.latest = LastCheck::Empty;
            self.reconcile.declined.clear();
            self.reconcile.checked_at = None;
        }
        self.reconcile.campaign = owner;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_apply(&mut self, campaign: Uuid) -> HeldApply {
        self.set_check_owner(Some(campaign));
        HeldApply(self.reconcile.begin(true))
    }

    pub fn applying(&self) -> bool {
        self.reconcile
            .pending
            .as_ref()
            .is_some_and(|check| check.writing)
    }

    fn check_due(&self, active: Uuid) -> bool {
        let due = self.reconcile.campaign != Some(active)
            || self
                .reconcile
                .checked_at
                .is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        due && self.reconcile.pending.is_none()
    }

    pub fn review_detail(&self) -> Option<String> {
        let LastCheck::Changes(changes) = &self.reconcile.latest else {
            return None;
        };
        let count = changes.available;
        (count > 0).then(|| design::count(count, "to review", "to review"))
    }

    fn finish_check(&mut self, active: Option<Uuid>) -> bool {
        let Some(check) = &self.reconcile.pending else {
            return false;
        };
        let checked = match check.receiver.try_recv() {
            Ok(checked) => checked,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Checked::review(Err("The campaign package check stopped.".into()))
            }
        };
        self.reconcile.pending = None;
        let owner = self.reconcile.campaign;
        if owner != active {
            self.set_check_owner(None);
            return false;
        }
        self.reconcile.checked_at = Some(Instant::now());
        self.reconcile.latest = match checked.proposals {
            Ok(proposals) if proposals.is_empty() => {
                self.reconcile.declined.clear();
                LastCheck::Empty
            }
            Ok(proposals) => {
                if !self.reconcile.declined.is_empty() {
                    let keys: BTreeSet<_> = proposals.iter().map(|p| &p.key).collect();
                    self.reconcile.declined.retain(|key| keys.contains(key));
                }
                let available = proposals
                    .iter()
                    .filter(|item| item.blocked.is_none())
                    .count();
                LastCheck::Changes(Changes {
                    proposals,
                    available,
                    rows: None,
                })
            }
            Err(error) => LastCheck::Failed(error),
        };
        let clean = match checked.change {
            FinishedAct::Review => false,
            FinishedAct::Applied(Ok(applied)) => {
                let clean = applied.not_known().is_none()
                    && !applied
                        .lines()
                        .iter()
                        .any(|l| matches!(l.outcome, Outcome::NotDone { .. } | Outcome::Stale));
                self.show_applied(applied);
                self.refresh_pending = !self.dirty();
                clean
            }
            FinishedAct::Applied(Err(error)) => {
                self.answer = Some(error);
                false
            }
            FinishedAct::Undone(report, undone) => {
                let clean = matches!(&undone,Undone::Done{kept,faults} if kept.is_empty()&&faults.is_empty());
                self.refresh_pending = !self.dirty();
                let words = match undone {
                    Undone::Done { kept, faults } => {
                        let mut words = String::from("Apply undone.");
                        for path in kept {
                            words.push_str(&format!(
                                " Splat kept {}: it changed since the Apply.",
                                file_name(&path)
                            ));
                        }
                        if !faults.is_empty() {
                            words.push(' ');
                            words.push_str(&faults.join(" "));
                        }
                        words
                    }
                    Undone::Changed { path, refusal } => refusal.words(&path),
                    Undone::NotKnown { path, .. } => format!(
                        "Splat does not know what {} held before the Apply.",
                        file_name(&path)
                    ),
                    Undone::Needed { note, user } => format!(
                        "{user} needs {}, which the Undo would remove.",
                        file_name(&note)
                    ),
                    Undone::NeedsRepair(words) => format!(
                        "Undo did not work: {words} Review the affected notes before making another change."
                    ),
                    Undone::Refused(words) => {
                        self.answer = Some(format!(
                            "Undo did not work: {words} Check the file and try Undo again."
                        ));
                        self.show_applied(report);
                        return false;
                    }
                };
                self.acts.say("apply", words);
                clean
            }
        };
        clean && !matches!(self.reconcile.latest, LastCheck::Failed(_))
    }

    pub fn show_applied(&mut self, applied: Applied) {
        let mut words = Vec::new();
        if applied.done() > 0 {
            words.push(format!(
                "{} applied.",
                design::count(applied.done(), "change", "changes")
            ));
        } else if applied.wrote() {
            words.push("Apply changed some files.".into());
        } else {
            words.push("Nothing was applied.".into());
        }
        let mut stale = 0;
        let mut archives = BTreeSet::new();
        for line in applied.lines() {
            match &line.outcome {
                Outcome::Stale => stale += 1,
                Outcome::Removed {
                    archived: Some(path),
                } => {
                    archives.insert(path);
                }
                Outcome::NotDone {
                    reason,
                    added,
                    archived,
                } => {
                    words.push(format!(
                        "Splat could not finish the change to {}. {reason}",
                        line.proposal.name
                    ));
                    if let Some(path) = added {
                        words.push(format!(
                            "Splat added the D&D Beyond data to {}.",
                            file_name(path)
                        ));
                    }
                    if let Some(path) = archived {
                        words.push(format!("Its note is archived at {}.", file_name(path)));
                    }
                }
                _ => {}
            }
        }
        if !archives.is_empty() {
            words.push(
                if archives.len() == 1 {
                    "The old note is archived beside its path."
                } else {
                    "The old notes are archived beside their paths."
                }
                .into(),
            );
        }
        if stale > 0 {
            words.push(format!(
                "Splat skipped {} because the review is out of date.",
                design::count(stale, "change", "changes")
            ));
        }
        if let Some((path, _)) = applied.not_known() {
            words.push(format!(
                "This Apply has no Undo: Splat cannot verify the original contents of {}.",
                file_name(path)
            ));
        }
        if applied.undoable() {
            self.acts
                .done("apply", words.join(" "), "Undo apply", move |page| {
                    if page.applying() {
                        return Err("Wait for the changes to finish.".into());
                    }
                    page.undo_apply = Some(applied.clone());
                    Ok(())
                });
        } else {
            self.acts.say("apply", words.join(" "));
        }
    }

    fn start_check(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        campaign: Campaign,
        act: Option<Act>,
    ) {
        self.set_check_owner(Some(campaign.id));
        let modules = campaigns.modules().to_vec();
        let writing = act.is_some();
        let receiver = ctx.background(move || {
            let destinations = || crate::content_workspace::destinations(&campaign.path, &modules);
            let records = campaign.dndbeyond_campaign_id.as_ref().map_or_else(
                || Ok(Vec::new()),
                |remote| {
                    crate::hermetic::character_cache()
                        .and_then(|cache| cache.load_all(campaign.id, remote))
                },
            );
            let change = match act {
                Some(Act::Apply(reviewed)) => {
                    FinishedAct::Applied(records.as_ref().map_err(Clone::clone).map(|records| {
                        campaign_package::apply(&campaign.path, &destinations(), records, &reviewed)
                    }))
                }
                Some(Act::Undo(report)) => {
                    let done = report.undo();
                    FinishedAct::Undone(report, done)
                }
                None => FinishedAct::Review,
            };
            let proposals = records.and_then(|records| {
                campaign_package::check(&campaign.path, &destinations(), &records)
            });
            Checked { change, proposals }
        });
        self.reconcile.pending = Some(PendingCheck { receiver, writing });
    }

    pub fn refresh_destination(&mut self, root: &std::path::Path) {
        if !self.dirty() && self.active.is_some() {
            self.refresh_pending = true;
        } else if self
            .active
            .as_ref()
            .is_some_and(|campaign| campaign.path == root)
        {
            if self.snapshot.as_ref().is_some_and(|snapshot| {
                let doc = &snapshot.document;
                note_path(root, &doc.path)
                    .ok()
                    .and_then(|path| fs::read(path).ok())
                    .as_deref()
                    != doc.baseline.as_deref().map(str::as_bytes)
            }) {
                self.refresh_pending = true;
            } else {
                self.uses.stale = true;
            }
        }
    }

    pub fn end_superseded(&mut self) {
        self.checks.retain(|key, valid| {
            if !valid() {
                self.acts.changed(key);
                return false;
            }
            self.acts.of(key).is_some()
        });
    }

    fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns, campaign: Campaign) {
        self.end_superseded();
        self.clear_choices();
        self.refresh_pending = false;
        self.reconcile.checked_at = None;
        if self.active.as_ref().is_none_or(|old| old.id != campaign.id) {
            self.search.clear();
            self.module = None;
        }
        self.disabled_selections = Arc::default();
        self.repairs.clear();
        self.active = Some(campaign.clone());
        self.snapshot = None;
        self.error = None;
        self.answer = None;
        self.start_read(ctx, campaigns, campaign);
    }

    fn start_read(&mut self, ctx: &StateContext, campaigns: &Campaigns, campaign: Campaign) {
        let modules = campaigns.modules().to_vec();
        let retired = campaigns.unregistered_modules().to_vec();
        self.pending = Some(ctx.background(move || {
            let (repairs, mut result) = load_snapshot(&campaign, &modules);
            if let Ok(snapshot) = &mut result {
                for choice in &snapshot.document.selections {
                    if let Some(known) = modules
                        .iter()
                        .chain(&retired)
                        .find(|m| Some(m.id) == choice.package.id)
                        && !known.path.is_dir()
                        && let Some(moved) = relocated_package(known, &modules)
                    {
                        snapshot.moved.insert(known.id, moved);
                    }
                }
            }
            (repairs, result)
        }));
    }

    fn take_load(&mut self, campaigns: &Campaigns) {
        let (mut repairs, result) = match self.pending.as_ref().map(|rx| rx.try_recv()) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => return,
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.pending = None;
                self.error = Some("Loading stopped. Try again.".into());
                return;
            }
            Some(Ok(loaded)) => loaded,
        };
        self.pending = None;
        let mut by_path: std::collections::HashMap<_, _> = repairs
            .iter()
            .enumerate()
            .map(|(at, row)| (row.path.clone(), at))
            .collect();
        for draft in self.repairs.drain(..).filter(Repair::dirty) {
            if let Some(&at) = by_path.get(&draft.path) {
                repairs[at] = draft;
            } else {
                by_path.insert(draft.path.clone(), repairs.len());
                repairs.push(draft);
            }
        }
        self.repairs = repairs;
        match result {
            Ok(mut snapshot) => {
                self.error = None;
                self.uses.loaded(&snapshot);
                self.user_pages.clear();
                campaigns.remember_campaign_document(&snapshot.document);
                let saved = snapshot.document.choices.base().clone();
                if self.saved_selections != saved {
                    self.clear_choices();
                    self.acts.changed("removed");
                }
                if let Some(previous) = self.snapshot.take()
                    && previous.document.changed()
                {
                    let before = previous
                        .conflicting_choices
                        .unwrap_or_else(|| std::mem::take(&mut self.saved_selections));
                    let choices = previous.document.ordered();
                    snapshot.conflicting_choices =
                        (before != saved && choices != *saved).then_some(before);
                    snapshot.document.replace(&snapshot.catalogue, choices);
                }
                self.saved_selections = saved;
                if self.module.is_none() {
                    self.dependencies = true;
                }
                self.snapshot = Some(snapshot);
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn errors_are_content(&self) -> bool {
        self.snapshot.is_none() && self.pending.is_none()
    }

    fn current(&mut self) -> Result<&mut Snapshot, String> {
        self.snapshot
            .as_mut()
            .ok_or_else(|| "Wait for the campaign to load.".to_string())
    }

    pub fn write_campaign_now(&mut self, campaigns: &mut Campaigns, active: &Campaign) {
        self.written(
            Some(active.clone()),
            "Campaign.md".into(),
            campaigns.write_campaign_again(active),
        )
    }

    fn written(
        &mut self,
        campaign: Option<Campaign>,
        name: String,
        result: Result<ManifestWrite, String>,
    ) {
        let write = match result {
            Ok(w) => std::rc::Rc::new(w),
            Err(e) => {
                self.answer = Some(e);
                return;
            }
        };
        let words = if campaign.is_some() {
            "Campaign.md was written again.".into()
        } else {
            format!("{name}: {}", write.message())
        };
        let key = format!("manifest:{name}");
        let check = write.clone();
        self.checks.insert(
            key.clone(),
            Box::new(move || !check.act().superseded() && check.on_disk()),
        );
        self.acts.done(
            key,
            words,
            format!("Undo write {}", write.path()),
            move |page| {
                if page.dirty() {
                    return Err("Save or discard package selections first.".into());
                }
                if let Some(active) = campaign.clone() {
                    let w = write.clone();
                    page.change = Some(Box::new(move |c| {
                        c.undo_campaign_write(&active, &w)?;
                        Ok(active.path)
                    }));
                } else {
                    write.undo()?;
                    page.refresh_pending = true;
                }
                Ok(())
            },
        );
        self.refresh_pending = true;
    }

    pub fn save_now(&mut self) {
        if !self.save_bar().is_some_and(|bar| bar.can_save()) {
            return;
        }
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        let catalogue = &snapshot.catalogue;
        let document = &mut snapshot.document;
        let mut choices = document.ordered();
        for selection in &mut choices {
            if let Some(module) = catalogue
                .resolve_ref(&selection.package)
                .ok()
                .and_then(|id| catalogue.modules.iter().find(|module| module.id == id))
            {
                selection.name = Some(module.name.clone());
            }
        }
        match document.save(catalogue, choices) {
            Ok(()) => {
                self.saved_selections = document.choices.base().clone();
                self.answer = None;
                self.error = None;
                self.wrote_choices();
            }
            Err(e) => self.answer = Some(e),
        }
    }

    pub fn manifests(&self, campaigns: &Campaigns) -> Vec<(Module, String, String, bool)> {
        let Some(s) = &self.snapshot else {
            return vec![];
        };
        campaigns
            .modules()
            .iter()
            .filter_map(|m| {
                let problem = s.catalogue.manifest_problems.get(&m.id)?;
                let path = &s.catalogue.entries.get(&m.id)?.entry.path;
                Some((
                    m.clone(),
                    path.clone(),
                    format!("{}: {problem}", s.label(m.id)),
                    manifest_on_disk(m, path, problem),
                ))
            })
            .collect()
    }

    pub fn write_manifest(&mut self, module: &Module, path: &str, exists: bool) {
        if !self.dirty() {
            self.written(
                None,
                module.name.clone(),
                ManifestWrite::write_as(module, path, exists),
            );
        }
    }

    pub fn missing(&self, campaigns: &Campaigns) -> Vec<Missing> {
        let Some(s) = &self.snapshot else {
            return vec![];
        };
        s.document
            .choices
            .base()
            .iter()
            .enumerate()
            .filter_map(|(index, selection)| {
                if s.catalogue
                    .resolve_ref(&selection.package)
                    .is_ok_and(|id| s.catalogue.modules.iter().any(|m| m.id == id))
                {
                    return None;
                }
                let id = selection.package.id.unwrap_or_default();
                let registered = campaigns.registered_module(id);
                let known = registered.or_else(|| campaigns.unregistered_module(id));
                let moved = s.moved.get(&id);
                let suggested = if let Some(m) = moved {
                    Some(("Use this folder", m.path.clone()))
                } else if registered.is_none() {
                    known.map(|m| ("Register it again", m.path.clone()))
                } else {
                    None
                };
                let mut words = if registered.is_none() && known.is_some() {
                    format!("{} is not registered.", selection.display_name())
                } else {
                    selection.unavailable_message()
                };
                if let Some(old) = known {
                    words = if let Some(m) = moved {
                        format!(
                            "{} moved from {}/ to {}/.",
                            m.name,
                            folder_words(&old.path),
                            folder_words(&m.path)
                        )
                    } else {
                        format!("{words} It was in {}/.", folder_words(&old.path))
                    };
                }
                let users = self.uses.of(selection, &s.catalogue);
                if let Some(w) = &users.words {
                    words.push(' ');
                    words.push_str(w);
                }
                Some(Missing {
                    index,
                    words,
                    users,
                    reference: selection.package.label(),
                    suggested,
                    parent: known.and_then(|m| m.path.parent().map(Into::into)),
                })
            })
            .collect()
    }

    pub fn find(&mut self, campaigns: &mut Campaigns, index: usize, folder: &std::path::Path) {
        if self.dirty() {
            return;
        }
        let Some(s) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.document.selections.get(index))
        else {
            return;
        };
        self.answer = (|| {
            let m = find_package_folder(&s.package, s.name.as_deref(), folder)?;
            let previous = campaigns.registered_module(m.id).cloned();
            campaigns.restore_module(m.clone(), previous.as_ref())?;
            let path = m.path.clone();
            self.change = Some(Box::new(move |_| Ok(path)));
            self.acts.done(
                format!("folder:{}", m.id),
                format!("Recovered “{}” in {}/.", m.name, folder_words(&m.path)),
                format!("Undo recover {}", m.name),
                move |page| {
                    let (m, old) = (m.clone(), previous.clone());
                    page.change = Some(Box::new(move |c| {
                        if let Some(old) = old {
                            c.restore_module(old.clone(), Some(&m))?;
                            Ok(old.path)
                        } else {
                            c.unregister_module(&m)?;
                            Ok(m.path)
                        }
                    }));
                    Ok(())
                },
            );
            Ok::<_, String>(())
        })()
        .err();
    }

    pub fn remove(&mut self, index: usize) {
        if self.selections_changed() {
            return;
        }
        let Some(s) = &mut self.snapshot else { return };
        let d = &mut s.document;
        let before = d.selections.clone();
        let Some(selection) = before.get(index) else {
            return;
        };
        let users = self.uses.of(selection, &s.catalogue);
        let name = selection.display_name();
        let mut after = before.clone();
        after.remove(index);
        if let Err(e) = d.save(&s.catalogue, after.clone()) {
            self.answer = Some(e);
            return;
        }
        self.saved_selections = d.choices.base().clone();
        let words = format!("Removed “{name}” from this campaign.");
        let undo = format!("Undo remove {name}");
        self.removed = Some(users);
        self.acts.done("removed", words, undo, move |page| {
            let s = page.current()?;
            if s.document.changed() || s.document.selections != after {
                return Err("Package selections changed. Review them here.".into());
            }
            s.document.save(&s.catalogue, before.clone())?;
            page.saved_selections = s.document.choices.base().clone();
            page.wrote_choices();
            Ok(())
        });
        self.wrote_choices();
    }
}

fn issue_errors<'c>(
    catalogue: &'c Catalogue,
    closure: &'c Closure,
    campaign_flags: &[splat::content::layout::Flag],
) -> Vec<&'c String> {
    catalogue
        .errors
        .iter()
        .filter(|error| {
            !campaign_flags.iter().any(|flag| {
                flag.words()
                    .map_or_else(|| error.contains(&flag.message), |w| error.contains(&w))
            }) && !catalogue.manifest_problems.iter().any(|(id, problem)| {
                error.contains(problem)
                    || catalogue
                        .entries
                        .get(id)
                        .is_some_and(|entry| error.contains(&entry.entry.path))
            })
        })
        .chain(
            closure
                .errors
                .iter()
                .filter(|error| !error.starts_with("Selected package unavailable: ")),
        )
        .collect()
}

pub fn load_snapshot(campaign: &Campaign, modules: &[Module]) -> Loaded {
    let repairs: Vec<Repair> = splat::content::read_folder(&campaign.path)
        .map(|folder| {
            folder
                .errors
                .iter()
                .filter_map(|e| {
                    let path = note_path(&campaign.path, &e.path).ok()?;
                    let text = match folder.text(&e.path) {
                        Some(text) => text.to_owned(),
                        None => fs::read_to_string(path).ok()?,
                    };
                    Some(Repair::new(e.path.clone(), text, campaign))
                })
                .collect()
        })
        .unwrap_or_default();
    let result = CampaignDocument::load_with_modules(campaign, modules).and_then(|document| {
        let catalogue = Catalogue::load(modules, Some(campaign))?;
        Ok(Snapshot::new(document, catalogue))
    });
    (repairs, result)
}

fn reason_names(reasons: &BTreeSet<String>) -> String {
    const LIMIT: usize = 8;
    let mut names = reasons
        .iter()
        .take(LIMIT)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if reasons.len() > LIMIT {
        names.push_str(&format!(" and {} more", reasons.len() - LIMIT));
    }
    names
}

fn needed_by(reasons: &BTreeSet<String>) -> String {
    format!("needed by {}", reason_names(reasons))
}
#[cfg(any(test, feature = "test-support"))]
pub struct HeldApply(mpsc::Sender<Checked>);
#[cfg(any(test, feature = "test-support"))]
impl HeldApply {
    pub fn vanish(self) {}

    pub fn finish_with(self, applied: Applied) {
        let _ = self.0.send(Checked::applied(Ok(applied)));
    }

    pub fn finish_undo(self, applied: Applied, undone: Undone) {
        let _ = self.0.send(Checked {
            change: FinishedAct::Undone(applied, undone),
            proposals: Ok(Vec::new()),
        });
    }

    pub fn finish(self) {
        self.finish_with(Applied::of_lines(Vec::new()));
    }
}
#[path = "campaign_content/recovery.rs"]
mod recovery;
#[cfg(any(test, feature = "test-support"))]
#[path = "campaign_content/tests.rs"]
mod tests;
#[path = "campaign_content/view.rs"]
pub mod view;
#[cfg(feature = "test-support")]
pub use tests::applied_changes_reload_the_catalogue_and_failures_are_shown;
