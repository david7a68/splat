pub use crate::content_workspace::repair_problem;
use crate::design::{
    count,
    memo::Revised,
    text_draft::{KeptCompare, TextDraft},
};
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
use splat::content::uses::UseTarget;
use splat_content_ui::file_batch::{Action as FileAction, FileState};
use std::path::{Path, PathBuf};
use std::{
    collections::BTreeSet,
    fs,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;
const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
use splat_content::matching::KeyedNames;
#[derive(Default)]
struct Uses {
    members: HashMap<Uuid, Arc<[UseTarget]>>,
    answers: std::cell::RefCell<Vec<(EntryRef, Arc<Usage>)>>,
}

impl Uses {
    fn of(&self, sel: &PackageSelection, c: &Catalogue) -> Arc<Usage> {
        let mut answers = self.answers.borrow_mut();
        if let Some((_, users)) = answers.iter().find(|(r, _)| *r == sel.package) {
            return users.clone();
        }
        let known = sel
            .package
            .id
            .and_then(|id| self.members.get(&id))
            .map(AsRef::as_ref);
        let users = sel.campaign_users(c, c.campaign_files.as_deref(), known);
        let answer = Arc::new(Usage::new(users));
        answers.push((sel.package.clone(), answer.clone()));
        answer
    }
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
            .filter_map(|(id, n)| Some(((*id)?, n.clone())))
            .collect();
        let names = users
            .notes
            .iter()
            .take(3)
            .map(|(_, n)| n.as_str())
            .collect::<Vec<_>>();
        let mut names = design::and_list(&names);
        if users.notes.len() > 3 {
            names.push_str(&format!(" and {} more", users.notes.len() - 3));
        }
        let describe = |object: &str| {
            let mut parts = vec![];
            if !names.is_empty() {
                let verb = if users.notes.len() == 1 {
                    "uses"
                } else {
                    "use"
                };
                parts.push(format!("{names} {verb} {object}."));
            }
            if let Some(path) = users.unknown.first() {
                parts.push(format!("Splat cannot read what {path} needs."));
            }
            if users.partial {
                parts.push("Other notes may use these entries.".into());
            }
            (!parts.is_empty()).then(|| parts.join(" "))
        };
        Self {
            open,
            words: describe("its entries"),
            warning: describe("entries Splat cannot find"),
        }
    }
}

pub struct Snapshot {
    document: recovery::Document,
    moved: HashMap<Uuid, Module>,
    manifest_bytes: HashMap<PathBuf, Vec<u8>>,
    conflicting_choices: Option<Arc<Vec<PackageSelection>>>,
    catalogue: Arc<Catalogue>,
    closure: Closure,
    dependencies: crate::content_workspace::Dependencies,
    counts: HashMap<Uuid, PackageCounts>,
    affected: Vec<(Uuid, String)>,
    subtitles: HashMap<Uuid, String>,
    issues: Option<Arc<view::Issues>>,
    entry_ids: Option<KeptIds>,
    names: HashMap<Option<Uuid>, KeyedNames<Uuid>>,
    members: Vec<(Uuid, Arc<[UseTarget]>)>,
}

impl Snapshot {
    fn label(&self, module: Uuid) -> String {
        self.catalogue.package_label(module)
    }

    fn missing_name(&self, campaigns: &Campaigns, choice: &PackageSelection) -> String {
        choice
            .package
            .id
            .and_then(|id| campaigns.registered_module(id))
            .map_or_else(|| choice.display_name().to_owned(), |m| self.label(m.id))
    }

    fn entry_owner(&self, entry: &crate::content_workspace::IndexedEntry) -> String {
        if entry.private {
            "Campaign".to_owned()
        } else {
            self.label(entry.owner)
        }
    }

    fn new(document: CampaignDocument, catalogue: Arc<Catalogue>) -> Self {
        let mut names = HashMap::new();
        for m in &catalogue.modules {
            if !m.private {
                let entries = m.entries.iter().filter(|id| catalogue.selectable(**id));
                names.insert(
                    Some(m.id),
                    KeyedNames::new(
                        entries.map(|id| (*id, catalogue.entries[id].entry.name.as_str())),
                    ),
                );
            }
        }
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
        let mut snapshot = Self {
            conflicting_choices: None,
            moved: Default::default(),
            manifest_bytes: Default::default(),
            members,
            closure: Closure::default(),
            dependencies: crate::content_workspace::Dependencies::new(&catalogue),
            counts: HashMap::new(),
            affected,
            subtitles: crate::library::catalogue_subtitles(&catalogue),
            catalogue,
            issues: None,
            entry_ids: None,
            names,
            document,
        };
        snapshot.refresh();
        snapshot
    }

    fn refresh(&mut self) {
        if !self.document.recount {
            return;
        }
        let c = &self.catalogue;
        let mut closure = c.closure(&self.document.ordered(), self.document.campaign.id);
        self.dependencies.reset(&closure, &self.catalogue);
        for id in closure.required.keys().copied().collect::<Vec<_>>() {
            Self::distinct_reasons(&self.catalogue, &mut closure, &id);
        }
        let names = closure
            .required
            .keys()
            .map(|id| (*id, self.catalogue.entries[id].entry.name.as_str()));
        self.names.insert(None, KeyedNames::new(names));
        self.entry_ids = None;
        self.counts.clear();
        for m in c.modules.iter().filter(|m| !m.private) {
            let mut n = PackageCounts::default();
            for id in m.entries.iter().filter(|id| c.selectable(**id)) {
                n.total += 1;
                n.required += usize::from(closure.required.contains_key(id));
                n.ticked +=
                    usize::from(closure.required.contains_key(id) || closure.direct.contains(id));
            }
            self.counts.insert(m.id, n);
        }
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
        for (user, label) in CampaignContent::duplicate_labels(catalogue, users.iter()) {
            reasons.remove(&catalogue.entries[&user].entry.name);
            reasons.insert(label);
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
                let names = self.names.entry(None).or_default();
                if required {
                    names.put(id, &entry.entry.name);
                } else {
                    names.remove(&id);
                }
                if self
                    .entry_ids
                    .as_ref()
                    .is_some_and(|((package, _), _)| package.is_none())
                {
                    self.entry_ids = None;
                }
            }
            if self.catalogue.selectable(id)
                && let Some(counts) = self.counts.get_mut(&entry.owner)
            {
                let ticked = usize::from(required || self.closure.direct.contains(&id));
                let before = usize::from(was_required || was_direct);
                counts.required =
                    counts.required + usize::from(required) - usize::from(was_required);
                counts.ticked = counts.ticked + ticked - before;
            }
        }
        self.issues = None;
    }
}
#[derive(Default)]
struct PackageCounts {
    total: usize,
    required: usize,
    ticked: usize,
}

type KeptIds = ((Option<Uuid>, String), Arc<Vec<Uuid>>);

pub struct Repair {
    pub path: String,
    baseline: Revised<String>,
    pub draft: TextDraft,
    same: KeptCompare,
    pub refusal: Option<String>,
    pub error_line: Option<usize>,
    pub failure: Option<String>,
}

impl Repair {
    fn new(path: String, text: String, campaign: &Campaign) -> Self {
        let mut repair = Self {
            path,
            baseline: Revised::new(text.clone()),
            draft: TextDraft::new(text),
            same: KeptCompare::default(),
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

    pub fn dirty(&self) -> bool {
        !self
            .draft
            .same_as(self.baseline.revision(), &self.baseline, &self.same)
    }

    fn save(&mut self, campaign: &Campaign) -> bool {
        self.check(campaign);
        self.failure = None;
        if self.refusal.is_some() {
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
        self.failure = result.err();
        self.failure.is_none()
    }
}
type Loaded = (Vec<Repair>, Result<Snapshot, String>);
type Checked = (FinishedAct, Result<Vec<Proposal>, String>);
enum FinishedAct {
    Review,
    Applied(Applied),
    Undone(Applied, Undone),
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
    review: Option<Arc<view::ReviewRows>>,
    failure: Option<String>,
    declined: BTreeSet<String>,
    declined_on_hold: usize,
}

impl Reconcile {
    fn match_choices(&mut self) {
        let Some(review) = &self.review else { return };
        self.declined = review
            .rows
            .iter()
            .filter(|p| self.declined.contains(&p.key))
            .map(|p| p.key.clone())
            .collect();
        self.declined_on_hold = review.rows[review.available..]
            .iter()
            .filter(|p| self.declined.contains(&p.key))
            .count();
    }
}
struct PendingCheck {
    receiver: mpsc::Receiver<Checked>,
    writing: bool,
}
const MISSING_CAMPAIGN: &str = "Campaign.md is missing";

fn file_name(path: &Path) -> String {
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
    undo_apply: Option<Applied>,
    reconcile: Reconcile,
    active: Option<Campaign>,
    pending: Option<mpsc::Receiver<Loaded>>,
    snapshot: Option<Snapshot>,
    saved_selections: Arc<Vec<PackageSelection>>,
    pub module: Option<Uuid>,
    pub search: String,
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

pub struct Missing {
    pub index: usize,
    pub words: String,
    pub users: Arc<Usage>,
    pub reference: String,
    pub suggested: Option<(&'static str, PathBuf)>,
    pub parent: Option<PathBuf>,
}

fn find_package_folder(
    reference: &EntryRef,
    name: Option<&str>,
    folder: &Path,
) -> Result<Module, String> {
    let module = crate::library::local_module(folder)?;
    let matches = if let Some(id) = reference.id {
        id == module.id
    } else {
        let catalogue = Catalogue::load(std::slice::from_ref(&module), None)?;
        catalogue.resolve_ref(reference).ok() == Some(module.id)
    };
    if !matches {
        let picked = file_name(folder);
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

fn folder_words(path: &Path) -> String {
    let from = path.parent().and_then(Path::parent);
    from.and_then(|p| path.strip_prefix(p).ok())
        .unwrap_or(path)
        .display()
        .to_string()
}

impl CampaignContent {
    pub fn apply_package_change(&mut self, campaigns: &mut Campaigns) -> Option<PathBuf> {
        let path = campaigns.package_refresh.take()?;
        self.refresh_pending = true;
        self.answer = None;
        Some(path)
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
        self.loading()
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

    pub fn repairs(&self) -> &[Repair] {
        &self.repairs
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
        let Some(s) = &self.snapshot else {
            return String::new();
        };
        let n: usize = s.counts.values().map(|p| p.ticked).sum();
        let count = if n == 0 {
            "0 package entries".into()
        } else {
            count(n, "package entry", "package entries")
        };
        if s.document.changed() {
            format!("{count} after saving")
        } else {
            format!("{count} available")
        }
    }

    pub fn tick(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> bool {
        let id = campaigns.active_id();
        if self.active.as_ref().is_some_and(|c| Some(c.id) != id) {
            self.acts.clear();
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
            self.reconcile = Reconcile {
                campaign: owner,
                ..Default::default()
            };
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_apply(&mut self, campaign: Uuid) -> HeldApply {
        self.set_check_owner(Some(campaign));
        let (sender, receiver) = mpsc::channel();
        self.reconcile.pending = Some(PendingCheck {
            receiver,
            writing: true,
        });
        HeldApply(sender)
    }

    pub fn applying(&self) -> bool {
        self.undo_apply.is_some()
            || self
                .reconcile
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
        let n = self.reconcile.review.as_ref()?.available;
        (n > 0).then(|| format!("{n} to review"))
    }

    fn finish_check(&mut self, active: Option<Uuid>) -> bool {
        let Some(check) = &self.reconcile.pending else {
            return false;
        };
        let (change, proposals) = match check.receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => (
                FinishedAct::Review,
                Err("The campaign package check stopped.".into()),
            ),
        };
        let r = &mut self.reconcile;
        r.pending = None;
        if r.campaign != active {
            self.set_check_owner(None);
            return false;
        }
        r.checked_at = Some(Instant::now());
        r.review = None;
        r.failure = proposals
            .map(|rows| {
                if rows.is_empty() {
                    r.declined.clear();
                } else {
                    r.review = Some(Arc::new(view::ReviewRows::new(rows)));
                    r.match_choices();
                }
            })
            .err();
        let clean = match change {
            FinishedAct::Review => false,
            FinishedAct::Applied(applied) => {
                let clean =
                    applied.not_known().is_none() && applied.done() == applied.lines().len();
                if clean || applied.wrote() {
                    self.refresh_pending = !self.dirty();
                }
                self.show_applied(applied);
                clean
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
                        self.refresh_pending = false;
                        self.answer = Some(format!(
                            "Undo did not work: {words} Check the file and try Undo again."
                        ));
                        if self.acts.of("apply").is_none() {
                            self.show_applied(report);
                        }
                        return false;
                    }
                };
                self.acts.say("apply", words);
                clean
            }
        };
        clean && self.reconcile.failure.is_none()
    }

    pub fn show_applied(&mut self, applied: Applied) {
        let mut words = match applied.done() {
            0 if applied.wrote() => "Apply changed some files.".into(),
            0 => "Nothing was applied.".into(),
            n => format!("{} applied.", count(n, "change", "changes")),
        };
        let mut archives = 0;
        let mut stale = 0;
        for line in applied.lines() {
            match &line.outcome {
                Outcome::Stale => stale += 1,
                Outcome::Removed { archived: Some(_) } => archives += 1,
                Outcome::NotDone {
                    reason,
                    added,
                    archived,
                } => {
                    let name = &line.proposal.name;
                    words += &format!(" Splat could not finish the change to {name}. {reason}");
                    if let Some(path) = added {
                        words +=
                            &format!(" Splat added the D&D Beyond data to {}.", file_name(path));
                    }
                    if let Some(path) = archived {
                        words += &format!(" Its note is archived at {}.", file_name(path));
                    }
                }
                _ => {}
            }
        }
        words += match archives {
            0 => "",
            1 => " The old note is archived beside its path.",
            _ => " The old notes are archived beside their paths.",
        };
        if stale > 0 {
            let skipped = count(stale, "change", "changes");
            words += &format!(" Splat skipped {skipped} because the review is out of date.");
        }
        if let Some((path, _)) = applied.not_known() {
            let name = file_name(path);
            words += &format!(
                " This Apply has no Undo: Splat cannot verify the original contents of {name}."
            );
        }
        if applied.undoable() {
            self.acts.done("apply", words, "Undo apply", move |page| {
                if page.applying() {
                    return Err("Wait for the changes to finish.".into());
                }
                page.undo_apply = Some(applied.clone());
                Ok(())
            });
        } else if applied.wrote() {
            self.acts.say("apply", words);
        } else {
            self.answer = Some(words);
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
                    let Ok(ref saved) = records else {
                        return (FinishedAct::Review, Err(records.unwrap_err()));
                    };
                    FinishedAct::Applied(campaign_package::apply(
                        &campaign.path,
                        &destinations(),
                        saved,
                        &reviewed,
                    ))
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
            (change, proposals)
        });
        self.reconcile.pending = Some(PendingCheck { receiver, writing });
    }

    pub fn refresh_destination(&mut self, _root: &Path) {
        self.refresh_pending = self.active.is_some();
    }

    pub fn reload_now(&mut self, ctx: &StateContext, campaigns: &Campaigns, campaign: &Campaign) {
        self.clear_choices();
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
        self.start_read(ctx, campaigns, campaign.clone());
    }

    fn start_read(&mut self, ctx: &StateContext, campaigns: &Campaigns, campaign: Campaign) {
        self.refresh_pending = false;
        self.reconcile.checked_at = None;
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
        let by_path: HashMap<_, _> = repairs
            .iter()
            .enumerate()
            .map(|(at, row)| (row.path.clone(), at))
            .collect();
        for draft in self.repairs.drain(..).filter(Repair::dirty) {
            if let Some(&at) = by_path.get(&draft.path) {
                repairs[at] = draft;
            } else {
                repairs.push(draft);
            }
        }
        self.repairs = repairs;
        match result {
            Ok(mut snapshot) => {
                self.error = None;
                self.uses.answers.get_mut().clear();
                self.uses
                    .members
                    .extend(std::mem::take(&mut snapshot.members));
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
                if !snapshot.names.contains_key(&self.module) {
                    self.module = None;
                }
                self.snapshot = Some(snapshot);
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn current(&mut self) -> Result<&mut Snapshot, String> {
        self.snapshot
            .as_mut()
            .ok_or_else(|| "Wait for the campaign to load.".to_string())
    }

    pub fn write_campaign_now(&mut self, campaigns: &mut Campaigns, active: &Campaign) {
        let write = campaigns.write_campaign_again(active);
        let restored = campaigns.active_campaign();
        self.written(campaigns, active.id, None, write, restored)
    }

    fn written(
        &mut self,
        campaigns: &mut Campaigns,
        id: Uuid,
        name: Option<&str>,
        result: Result<ManifestWrite, String>,
        active: Option<Campaign>,
    ) {
        let write = match result {
            Ok(w) => std::rc::Rc::new(w),
            Err(e) => {
                self.answer = Some(e);
                return;
            }
        };
        let words = match name {
            None => "Campaign.md was written again.".into(),
            Some(label) => format!("{label}: {}", write.message()),
        };
        campaigns.manifests.insert(id, write.clone());
        campaigns.packages.done(
            id,
            words,
            format!("Undo write {}", write.path()),
            move |c| {
                let path = if let Some(active) = &active {
                    c.undo_campaign_write(active, &write)?;
                    active.path.clone()
                } else {
                    write.undo()?
                };
                c.package_refresh = Some(path);
                Ok(())
            },
        );
        self.refresh_pending = true;
        self.answer = None;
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

    pub fn write_manifest(
        &mut self,
        campaigns: &mut Campaigns,
        module: &Module,
        path: &str,
        exists: bool,
    ) {
        if !self.dirty() {
            let file = module.path.join(path);
            let Some(snapshot) = &self.snapshot else {
                return;
            };
            let before = snapshot.manifest_bytes.get(&file).map(Vec::as_slice);
            if campaigns.registered_module(module.id) != Some(module)
                || before.is_some() != exists
                || FileState::read(&file, before)
                    .verify(FileAction::Manifest(path))
                    .is_err()
            {
                self.answer = Some(format!(
                    "{} changed or cannot be read. Reload before replacing it.",
                    file.display()
                ));
                return;
            }
            self.written(
                campaigns,
                module.id,
                Some(&module.name),
                ManifestWrite::write_as(module, path, exists),
                None,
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
                let name = s.missing_name(campaigns, selection);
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
                    format!("{name} is not registered.")
                } else {
                    format!("Splat cannot find {name}.")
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

    pub fn find(&mut self, campaigns: &mut Campaigns, index: usize, folder: &Path) {
        if self.dirty() {
            return;
        }
        let Some(s) = &self.snapshot else {
            return;
        };
        let Some(choice) = s.document.selections.get(index) else {
            return;
        };
        let name = s.missing_name(campaigns, choice);
        self.answer = (|| {
            let m = find_package_folder(&choice.package, Some(&name), folder)?;
            let previous = campaigns.registered_module(m.id).cloned();
            campaigns.restore_module(m.clone(), previous.as_ref())?;
            campaigns.package_refresh = Some(m.path.clone());
            campaigns.packages.done(
                format!("folder:{}", m.id),
                format!("Recovered “{}” in {}/.", m.name, folder_words(&m.path)),
                format!("Undo recover {} in {}/", m.name, folder_words(&m.path)),
                move |c| {
                    let path = if let Some(old) = &previous {
                        c.restore_module(old.clone(), Some(&m))?;
                        &old.path
                    } else {
                        c.unregister_module(&m)?;
                        &m.path
                    };
                    c.package_refresh = Some(path.clone());
                    Ok(())
                },
            );
            Ok::<_, String>(())
        })()
        .err();
    }

    pub fn remove(&mut self, campaigns: &Campaigns, index: usize) {
        if self.selections_changed() {
            return;
        }
        let Some(s) = &mut self.snapshot else { return };
        if s.conflicting_choices.is_some() {
            self.answer = Some(recovery::CHANGED.into());
            return;
        }
        let before = s.document.selections.clone();
        let Some(selection) = before.get(index) else {
            return;
        };
        let users = self.uses.of(selection, &s.catalogue);
        let name = s.missing_name(campaigns, selection);
        let d = &mut s.document;
        let mut after = before.clone();
        after.remove(index);
        if let Err(e) = d.save(&s.catalogue, after) {
            self.answer = Some(e);
            return;
        }
        self.saved_selections = d.choices.base().clone();
        let after = d.selections.clone();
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
        let mut snapshot = Snapshot::new(document, catalogue);
        for module in modules {
            if snapshot
                .catalogue
                .manifest_problems
                .contains_key(&module.id)
                && let Some(entry) = snapshot.catalogue.entries.get(&module.id)
            {
                let path = module.path.join(&entry.entry.path);
                if let Ok(bytes) = fs::read(&path) {
                    snapshot.manifest_bytes.insert(path, bytes);
                }
            }
        }
        Ok(snapshot)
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

    pub fn finish(self) {
        let _ = self
            .0
            .send((FinishedAct::Applied(Applied::of_lines(vec![])), Ok(vec![])));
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
