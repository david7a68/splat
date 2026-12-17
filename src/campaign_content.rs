//! What a campaign uses: package selections, and the repair of invalid notes. This is
//! a rare setup task, so it stays calm, with one scrolling list at 2,000+ rows.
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
use splat::character::campaign_package::{
    self, Applied, Left, NotKnown, Outcome, Proposal, Undone,
};
use splat::content::{Folder, uses::UseTarget};
use splat_content_ui::file_batch::{Action as FileAction, FileState};
use std::{
    collections::BTreeSet,
    fs,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// Sheets refresh in the background, so the campaign package needs another look now and then.
const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);

/// What the campaign's notes use, for the package questions (`PackageSelection::campaign_users`),
/// current apart from the selection draft. The page owns it; a load of the campaign replaces its
/// files, and a change while a draft keeps the page from loading reads the campaign folder
/// alone (`Uses::follow`). Each reading keeps the uses of the files that did not change
/// (`Folder::users`), so a change reads only the changed files.
/// A reading of a campaign folder, as `read_folder` gives it.
type Reading = Result<Arc<Folder>, String>;

#[derive(Default)]
struct Uses {
    /// The active campaign folder's last reading.
    files: Option<Arc<Folder>>,
    /// What could open each package's entries when a load last saw it: the answer for a
    /// package that moved or is gone. A later load that sees the package replaces it.
    members: std::collections::HashMap<Uuid, Arc<[UseTarget]>>,
    /// A reading of the campaign folder under way, and its folder.
    pending: Option<(std::path::PathBuf, mpsc::Receiver<Reading>)>,
    /// A change came while a draft kept the page from loading.
    stale: bool,
    /// Each answer a frame asked for (`of`), with the files' generation it was made for: a
    /// frame that shows one reads it here. A load clears them.
    answers: std::sync::Mutex<Vec<(EntryRef, u64, Arc<Usage>)>>,
}

#[derive(Default, Debug)]
struct Usage {
    users: PackageUsers,
    open: Vec<(Uuid, String)>,
    words: Option<design::outcome::Sentence>,
    owner: Uuid,
}

impl std::ops::Deref for Usage {
    type Target = PackageUsers;
    fn deref(&self) -> &PackageUsers {
        &self.users
    }
}

#[cfg(test)]
thread_local! { static LABEL_COPIES: std::cell::Cell<usize> = const {std::cell::Cell::new(0)}; }

impl Usage {
    fn new(owner: Uuid, users: PackageUsers) -> Self {
        let open = users
            .notes
            .iter()
            .filter_map(|(id, name)| {
                let id = (*id)?;
                #[cfg(test)]
                LABEL_COPIES.set(LABEL_COPIES.get() + 1);
                Some((id, name.clone()))
            })
            .collect();
        let words = users_words(&users, false);
        Self {
            owner,
            users,
            open,
            words,
        }
    }

    fn actions(
        &self,
        mut fault: design::outcome::FaultMessage<ContentPress>,
        start: usize,
    ) -> design::outcome::FaultMessage<ContentPress> {
        use design::outcome::{Choice, ChoiceKind, MessageChoice};
        const PAGE: usize = 4;
        let start = start.min(self.open.len().saturating_sub(1) / PAGE * PAGE);
        let end = (start + PAGE).min(self.open.len());
        for (id, name) in &self.open[start..end] {
            fault = fault.choice(Choice::named_as(
                ChoiceKind::Safe,
                crate::choice!("Open {}", name),
                ContentPress::OpenEntry(*id),
            ));
        }
        if start > PAGE {
            fault = fault.choice(Choice::new(
                MessageChoice::Choice("First notes"),
                ContentPress::Users(self.owner, 0),
            ));
        }
        if start > 0 {
            fault = fault.choice(Choice::new(
                MessageChoice::Choice("Previous notes"),
                ContentPress::Users(self.owner, start - PAGE),
            ));
        }
        if end < self.open.len() {
            fault = fault.choice(Choice::new(
                MessageChoice::Choice("Next notes"),
                ContentPress::Users(self.owner, end),
            ));
        }
        if end + PAGE < self.open.len() {
            fault = fault.choice(Choice::new(
                MessageChoice::Choice("Last notes"),
                ContentPress::Users(self.owner, (self.open.len() - 1) / PAGE * PAGE),
            ));
        }
        fault
    }
}

impl Uses {
    /// The answer for `selection`, kept until the files are read again or a load comes in.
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
        let users = Arc::new(Usage::new(selection.package.id.unwrap_or_default(), users));
        answers.retain(|(asked, made, _)| asked != &selection.package && *made == generation);
        answers.push((selection.package.clone(), generation, users.clone()));
        users
    }

    /// A load came in: its campaign files, and the packages it saw.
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

    /// The frame's step: a reading that came in, and a new reading after a change.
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
    /// If the recovered choices and Campaign.md both changed, Discard shows the current file.
    /// Until then, no action may write the old choices over it.
    conflicting_choices: Option<Arc<Vec<PackageSelection>>>,
    catalogue: Arc<Catalogue>,
    /// The document's choices and what they require. Edits set `document.recount`
    /// until the counts are updated in place or `refresh` rebuilds them.
    closure: Closure,
    dependencies: crate::content_workspace::Dependencies,
    /// The entries the closure needs, by name, with their words (`Needed`).
    needed: Needed,
    /// What the page shows on each frame from the catalogue and the closure (`Counted`).
    counted: Counted,
    subtitles: std::collections::HashMap<Uuid, String>,
    /// The issue list's error lines (`issue_errors`), worked out once for this catalogue and
    /// closure: a reload makes a new snapshot, and a new closure drops them (`selection_bar`).
    issues: Option<Vec<String>>,
    /// The chosen package's selectable entries that match the search, sorted by name, for the
    /// package and search words they were worked out for (`view::entry_ids`). A reload makes a
    /// new snapshot, which drops them.
    entry_ids: Option<KeptIds>,
    /// Each package's entry names, in its entry order, for the search (`view::entry_ids`): made
    /// with the snapshot, in the background load, so a search reads only the entries its words
    /// can match and a draw makes nothing. A reload makes a new snapshot, and them with it.
    entry_words: std::collections::HashMap<Uuid, splat_content::matching::LiteralIndex>,
    /// What could open each chosen package's entries, as this load saw them (`Uses::members`).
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

    /// The one way to make a snapshot: the closure of the document's selections, the
    /// subtitles, and each package's name index, worked out from `catalogue` once.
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

    /// Replace dependent answers together after a load or a change to the dependency graph.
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
        // Only repeated names need the full menu labels. Keep the separate reasons
        // from broken files, which have no Lookup ID. Do this once per closure.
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
        #[cfg(any(test, feature = "test-support"))]
        view::CATALOGUE_READ.with(|count| count.set(count.get() + changes.len()));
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

/// What Campaign → Packages shows on each frame from the catalogue and the closure, worked out
/// where they change (`Snapshot::close`), so a frame reads no catalogue: the campaign's
/// encounters with a reference that does not resolve, and each package's counts.
#[derive(Default)]
struct Counted {
    chosen: usize,
    /// The affected encounters: id and name.
    affected: Vec<(Uuid, String)>,
    packages: std::collections::HashMap<Uuid, PackageCounts>,
}

/// One package's counts (`view::package_rows`).
#[derive(Default)]
struct PackageCounts {
    /// Its entries a campaign can choose.
    total: usize,
    /// Those the closure needs and the DM did not choose.
    required: usize,
    ticked: usize,
}

impl Counted {
    fn new(catalogue: &Catalogue, closure: &Closure) -> Self {
        let mut read = 0;
        let affected = catalogue
            .entries
            .values()
            .inspect(|_| read += 1)
            .filter(|entry| entry.private && entry.entry.kind == "encounter")
            .filter(|entry| {
                // Unknown requirements stop the closure, which names the note (`Closure::errors`).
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
                read += module.entries.len();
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
        #[cfg(any(test, feature = "test-support"))]
        view::CATALOGUE_READ.with(|count| count.set(count.get() + read));
        let _ = read;
        let chosen = packages.values().map(|counts| counts.ticked).sum();
        Self {
            affected,
            packages,
            chosen,
        }
    }
}

/// `Included automatically`: the entries the closure needs, sorted by name, with their names'
/// words (`matching::NameList`). Made with each closure (`Snapshot::close`), so `Find a needed
/// entry` reads only the names its words can be in, and keeps its matches for one search.
#[derive(Default)]
struct Needed {
    ids: Vec<Uuid>,
    positions: std::collections::HashMap<Uuid, usize>,
    names: splat_content::matching::NameList,
    /// The matches of the last search words (in lower case).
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

/// The index of `package`'s entry names, in its entry order. Each name it reads counts in
/// `view::NAMES_READ`, so a test sees a search that makes it.
fn entry_words(
    catalogue: &Catalogue,
    package: &crate::content_workspace::ModuleIndex,
) -> splat_content::matching::LiteralIndex {
    splat_content::matching::LiteralIndex::new(package.entries.len(), |at, add| {
        if let Some(entry) = catalogue.entries.get(&package.entries[at]) {
            #[cfg(any(test, feature = "test-support"))]
            view::NAMES_READ.with(|read| read.set(read.get() + 1));
            add(&entry.entry.name.to_lowercase());
        }
    })
}

/// Sorted entry ids, with the package and search words they were worked out for.
type KeptIds = ((Uuid, String), std::sync::Arc<Vec<Uuid>>);

impl Snapshot {
    /// The issue list's error lines for `campaign`, from the kept ones while they stand.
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
/// An invalid note in repair: its path, its text on disk and its draft, with Save's check of the
/// draft. The check runs only where the draft changes (a load, an edit, Discard, Undo discard), so
/// an unchanged frame neither hashes nor parses the text.
pub struct Repair {
    path: String,
    /// The text on disk, with its revision (layout PR 9b-C): `dirty` compares two revisions on
    /// a quiet frame.
    baseline: crate::design::memo::Revised<String>,
    draft: crate::design::text_draft::TextDraft,
    /// The last answer of `dirty`'s compare.
    same: crate::design::text_draft::KeptCompare,
    /// Why Save would refuse `draft`: Save's own check without writing, shared with World.
    refusal: Option<String>,
    /// The line of `draft` to mark.
    error_line: Option<usize>,
    /// A Save of this draft that failed on the disk: Save's reason. Only this repair owns it. It
    /// ends at this repair's next edit, its successful Save, a reload or another campaign.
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
    /// Ask Save's question of the draft again.
    fn check(&mut self, campaign: &Campaign) {
        (self.refusal, self.error_line) =
            crate::world::repair::refusal(campaign, &self.path, &self.draft);
    }
    /// The draft changed: check it again. A failed Save no longer describes it.
    fn draft_changed(&mut self, campaign: &Campaign, checks: &mut usize) {
        *checks += 1;
        self.check(campaign);
        self.failure = None;
    }
    fn dirty(&self) -> bool {
        !self
            .draft
            .same_as(self.baseline.revision(), &self.baseline, &self.same)
    }
    /// Save's check of the draft as the save row's typed diagnosis: the one value that gives
    /// the save row's `Invalid` and the footer's message of the same fault their tone (R41).
    /// A note that does not parse cannot be read, so it is an error in every place.
    fn diagnosis(&self) -> Option<design::save_row::Diagnosis<'_>> {
        self.refusal
            .as_deref()
            .map(design::save_row::Diagnosis::refused)
    }
    /// Save asks its own question again, then writes. A refusal is Invalid with its cause, never
    /// a failed Save: `Not saved.` belongs only to a write that failed on the disk. True when the
    /// draft was written.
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
            // The cause stays with this repair, in its state slot.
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
    /// An error means the cached sheets could not be loaded and Apply did not start.
    Applied(Result<Applied, String>),
    /// Keep the original report so a refused Undo can be tried again.
    Undone(AppliedReport, Undone),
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

/// What the check's worker does before it checks: it writes, so the campaign switch waits for
/// it (`applying`).
enum Act {
    /// The proposals the DM reviewed (`Apply N changes`).
    Apply(Vec<Proposal>),
    /// The Undo of the Apply that made this report.
    Undo(AppliedReport),
}
/// What the last check of the campaign package found. Nothing moves until the DM applies it.
#[derive(Default)]
struct Reconcile {
    campaign: Option<Uuid>,
    checked_at: Option<Instant>,
    pending: Option<PendingCheck>,
    latest: LastCheck,
    /// Keep unticked choices through a failed check.
    declined: BTreeSet<String>,
}

/// A failed check cannot leave an older list or sidebar count live.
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
    /// The review's rows as last made (`view::review`), until the proposals or the ticks
    /// change: a redraw does not word them again.
    rows: Option<std::sync::Arc<view::ReviewRows>>,
}

struct PendingCheck {
    receiver: mpsc::Receiver<Checked>,
    writing: bool,
}

impl Reconcile {
    fn begin(&mut self, writing: bool) -> mpsc::Sender<Checked> {
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(PendingCheck { receiver, writing });
        sender
    }
}

/// The error that says Campaign.md is missing, as `Campaigns` words it.
const MISSING_CAMPAIGN: &str = "Campaign.md is missing";

/// One result on the Campaign page. Each Undo stays with its own object and action; the
/// message space below `Save selections` lists every live one, newest first. A plain result
/// (no Undo) gives way to any newer result.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PageResult {
    CampaignWrite,
    /// A missing package's folder found again, by the package.
    Recovered(Uuid),
    Package(Uuid),
    Discarded,
    /// A package manifest written again, by the package.
    ManifestWrite(Uuid),
    Removed,
    /// A repair's discarded draft, by the stamp its Discard took (round 26: one order for every
    /// live Undo on the page, repairs' and the page's alike).
    RepairDiscard(u64),
    /// An Apply, and then its Undo: one result.
    Applied,
}

/// Who a Campaign page result belongs to: its campaign, and what it is about. One result per
/// kind and object (a package's manifest write, a repair's discarded draft), so a newer one of
/// the same kind and object replaces it, and a campaign switch hides it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PageOwner {
    campaign: Uuid,
    kind: PageResult,
}

design::results::result_scope!(PageOwner, campaign: Uuid);

enum PackageAction {
    Whole,
    Clear,
    Manual,
}

/// What a kept result's action left: its words and its Undo come from it, and only from it. The
/// store holds it with the result's ticket (one owner), so an Undo acts on the data its own
/// line showed, never on a newer action's.
enum Payload {
    CampaignWrite(crate::content_workspace::ManifestWrite),
    /// The found folder, and the registration it replaced.
    Recovered {
        module: Module,
        previous: Option<Module>,
    },
    /// Undo replaces only this package, including a switch to manual choices.
    Package {
        module: Uuid,
        name: String,
        before: Option<(usize, PackageSelection)>,
        action: PackageAction,
    },
    /// What `Discard` dropped, and the Campaign.md text it was a draft of.
    Discarded {
        file: std::path::PathBuf,
        selections: Vec<PackageSelection>,
        baseline: Option<String>,
        conflicting_choices: Option<Arc<Vec<PackageSelection>>>,
    },
    ManifestWrite {
        package: Uuid,
        name: String,
        write: crate::content_workspace::ManifestWrite,
    },
    Removed(RemovedPackage),
    /// A repair's discarded draft: its path and words, by the stamp its Discard took.
    RepairDiscard {
        baseline: String,
        stamp: u64,
        path: String,
        text: String,
    },
    /// What the Apply did, worded once when its result came in, with its record: its Undo.
    Applied(AppliedReport),
    /// What an Apply's Undo did, in the Apply's place: `done` when it put the files back (with
    /// the archives it kept), and `fault`, the words of what went wrong. Nothing of it is in the
    /// page's answer: it ends as a plain result ends.
    ApplyUndone {
        done: Option<design::outcome::Sentence>,
        fault: Option<String>,
    },
}

/// An Apply's report: what it did, choice by choice, and its words, made once from those
/// outcomes (`applied_words`). The kept line says what was applied; a warning under it says
/// what was not, for as long as the result lives.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AppliedReport {
    applied: Applied,
    /// `N changes applied.` and its archive sentence; None when nothing was applied.
    done: Option<design::outcome::Sentence>,
    /// Every other sentence (an old note that stays, unfinished, stale, not done), in order.
    left: Option<design::outcome::Sentence>,
    /// The words of the system's refusal of its Undo: nothing changed, and the Undo stays.
    undo_refused: Option<String>,
}

impl AppliedReport {
    /// Whether the Apply wrote and its record knows every file's bytes from before it: then
    /// its result has an Undo.
    fn undoable(&self) -> bool {
        self.applied.undoable()
    }

    fn of(applied: Applied) -> Self {
        let (done, left) = applied_words(&applied);
        Self {
            applied,
            done,
            left,
            undo_refused: None,
        }
    }

    /// Why an Apply that wrote has no Undo, by the file: its words follow the Apply's own.
    fn no_undo(&self) -> Option<design::outcome::Sentence> {
        let (path, why) = self.applied.not_known()?;
        let file = file_name(path);
        Some(match why {
            NotKnown::Unreadable => crate::sentence!(
                "This Apply has no Undo: Splat could not read {} before it changed it.",
                file
            ),
            NotKnown::Changed => crate::sentence!(
                "This Apply has no Undo: another program changed {} while Splat wrote it.",
                file
            ),
        })
    }
}

/// A path's file name, for words.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

impl Payload {
    fn kind(&self) -> PageResult {
        match self {
            Self::CampaignWrite(_) => PageResult::CampaignWrite,
            Self::Recovered { module, .. } => PageResult::Recovered(module.id),
            Self::Package { module, .. } => PageResult::Package(*module),
            Self::Discarded { .. } => PageResult::Discarded,
            Self::ManifestWrite { package, .. } => PageResult::ManifestWrite(*package),
            Self::Removed(_) => PageResult::Removed,
            Self::RepairDiscard { stamp, .. } => PageResult::RepairDiscard(*stamp),
            Self::Applied(_) | Self::ApplyUndone { .. } => PageResult::Applied,
        }
    }

    /// A plain result: it has no Undo, so any newer result ends it (`new_result!`). An Apply
    /// that wrote nothing is one; an Apply that wrote keeps its Undo through other acts.
    fn plain(&self) -> bool {
        match self {
            Self::ApplyUndone { .. } => true,
            Self::Applied(report) => !report.undoable(),
            _ => false,
        }
    }
}

/// A kept Campaign page result: its campaign and what its action left. Its words come from its
/// own payload; it lives until an end event of its own ends it.
struct PageKept {
    campaign: Uuid,
    payload: Payload,
}

impl design::results::Kept for PageKept {
    type Owner = PageOwner;
    // A newer action of another kind ends a plain result (`new_result!`), and the page
    // ends a result whose state went (`end_results`).
    // A reload checks each result against the files (`end_results` at the load).
    // Its Undo leaves the store only when it works (`undo_by`).
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> PageOwner {
        PageOwner {
            campaign: self.campaign,
            kind: self.payload.kind(),
        }
    }
}

/// The removal result of `campaign`, if it has one.
fn removal_of(
    results: &design::Results<PageOwner, PageKept>,
    campaign: Uuid,
) -> Option<&RemovedPackage> {
    let owner = PageOwner {
        campaign,
        kind: PageResult::Removed,
    };
    results
        .get(&owner)
        .and_then(|shown| match &shown.value().payload {
            Payload::Removed(removed) => Some(removed),
            _ => None,
        })
}

/// The Apply report of `campaign`, if it has one.
fn applied_of(
    results: &design::Results<PageOwner, PageKept>,
    campaign: Uuid,
) -> Option<&AppliedReport> {
    let owner = PageOwner {
        campaign,
        kind: PageResult::Applied,
    };
    results
        .get(&owner)
        .and_then(|shown| match &shown.value().payload {
            Payload::Applied(report) => Some(report),
            _ => None,
        })
}

/// End the results of one campaign whose payload `ends` names.
fn end_results(
    results: &mut design::Results<PageOwner, PageKept>,
    campaign: Uuid,
    ends: impl Fn(&Payload) -> bool,
) {
    let owners: Vec<PageOwner> = results
        .newest_first(&campaign)
        .map(|shown| shown.value())
        .filter(|kept| ends(&kept.payload))
        .map(design::results::Kept::owner)
        .collect();
    for owner in owners {
        results.owner_changed(&owner);
    }
}

/// A new result comes first, with the order its store issues at the action, and with its
/// payload. It ends the plain results, never another action's Undo. A macro, so it runs while
/// other fields of the page are borrowed.
macro_rules! new_result {
    ($page:expr, $payload:expr) => {
        let campaign = $page
            .active
            .as_ref()
            .map_or(Uuid::nil(), |active| active.id);
        end_results(&mut $page.results, campaign, Payload::plain);
        $page.results.record(PageKept {
            campaign,
            payload: $payload,
        });
        // A newer act's answer: a failed one is no longer the answer to the last act.
        $page.answer = None;
    };
}

/// `new_result!` as a function, for the shared acts (`view`).
fn new_result_of(page: &mut CampaignContent, payload: Payload) {
    new_result!(page, payload);
}

/// What the DM pressed in the page's footer: a result's Undo (its ticket names the result), an
/// encounter that a removal left without creatures, or the write of a missing Campaign.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentPress {
    Undo,
    WriteCampaign,
    /// A broken manifest's choices, by its package.
    OpenManifest(Uuid),
    WriteManifest(Uuid),
    /// An unavailable package's choices, by its place among the campaign's selections.
    UseFolder(usize),
    Register(usize),
    Find(usize),
    Remove(usize),
    /// An encounter: one that uses an unavailable package's creatures, or one that a removal
    /// left without creatures.
    OpenEntry(Uuid),
    Users(Uuid, usize),
    /// An unavailable package's details link: it shows or hides the package's reference.
    Details(usize),
}

/// What the Campaign page says is wrong, in its footer or its body. The tone comes from the
/// severity, as everywhere.
enum ContentFault<'a> {
    /// Save's or a load's error, or the change check's (the system's or the workspace's words).
    Error(&'a str),
    /// The write completed, but the system did not confirm it.
    Unsynced(&'a str),
    /// Campaign.md is missing: what Splat can write (the campaigns' preview words). A missing
    /// file is a warning (R41), as the missing manifests and folders are.
    MissingCampaign(&'a str),
    /// A note the page needs cannot be read; `problem` is Save's refusal or that the repair is
    /// not saved, while the repair is closed.
    Unreadable {
        path: &'a str,
        problem: Option<&'a str>,
    },
    /// A repair's Save failed on the disk.
    RepairNotSaved { path: &'a str, cause: &'a str },
    /// Save's own check refuses an open repair's draft: `found`, the diagnosis that also gives
    /// the repair's save row its word, so both say the fault in one tone (R41).
    RepairRefused {
        path: &'a str,
        found: &'a design::save_row::Diagnosis<'a>,
    },
    /// A package manifest that cannot be used; `on_disk`: it is there but broken (the error
    /// tone), else it is gone (a warning).
    Manifest {
        package: &'a str,
        problem: &'a str,
        on_disk: bool,
    },
    /// A chosen package that is not available, and where it was.
    Unavailable {
        message: &'a str,
        it_was: Option<&'a str>,
        /// The campaign notes that use its entries, in words (`users_words`).
        used_by: Option<&'a design::outcome::Sentence>,
        /// The package's reference, while its Technical details are open.
        reference: Option<&'a str>,
    },
    /// Campaign notes a package removal left using entries Splat cannot find.
    LeftWithout(&'a design::outcome::Sentence),
    /// What an Apply did not do, under its kept result.
    NotApplied(&'a design::outcome::Sentence),
}

impl design::outcome::Fault for ContentFault<'_> {
    fn severity(&self) -> design::outcome::Severity {
        use design::outcome::Severity;
        match self {
            Self::Error(_) | Self::Unreadable { .. } => Severity::CannotRead,
            Self::RepairNotSaved { .. } => Severity::NotSaved,
            Self::RepairRefused { found, .. } => match found.tone() {
                Some(design::Tone::Error) => Severity::CannotRead,
                _ => Severity::NeedsFixing,
            },
            Self::Manifest { on_disk: true, .. } => Severity::CannotRead,
            Self::Unsynced(_)
            | Self::MissingCampaign(_)
            | Self::Manifest { on_disk: false, .. }
            | Self::Unavailable { .. }
            | Self::LeftWithout(_)
            | Self::NotApplied(_) => Severity::NeedsFixing,
        }
    }

    fn place(&self) -> Option<design::outcome::FaultPlace<'_>> {
        match self {
            Self::RepairRefused { path, .. } => Some(design::outcome::FaultPlace {
                name: (*path).into(),
                line: None,
            }),
            _ => None,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "errors, refusals and manifest problems carry the system’s, the workspace’s or the content layer’s own words"
    )]
    fn cause(&self) -> design::outcome::Sentence {
        use design::outcome::Sentence;
        // `Sentence::outside` makes the first letter a capital. Words that start with a small
        // letter most often start with a path or a file name (`notes/a.md: …`, `package.md
        // changed on disk.`), so checked words come first and the path keeps its spelling.
        let outside = |words: &str| {
            let words = words.trim();
            if words.chars().next()?.is_lowercase() {
                Sentence::outside(format!("Problem: {words}"))
            } else {
                Sentence::outside(words)
            }
        };
        match self {
            Self::Error(error) | Self::Unsynced(error) => {
                outside(error).unwrap_or(crate::sentence!("Something went wrong."))
            }
            Self::MissingCampaign(preview) => {
                outside(preview).unwrap_or(crate::sentence!("Campaign.md is missing."))
            }
            Self::Unreadable { path, problem } => {
                let first = crate::sentence!("{} cannot be read. Fix it here or in World.", path);
                match problem.and_then(outside) {
                    Some(problem) => first.then(problem),
                    None => first,
                }
            }
            Self::RepairNotSaved { path, cause } => {
                let first = crate::sentence!("{} is not saved.", path);
                match outside(cause) {
                    Some(cause) => first.then(cause),
                    None => first,
                }
            }
            Self::RepairRefused { found, .. } => found
                .blocking()
                .and_then(&outside)
                .unwrap_or(crate::sentence!("This needs fixing.")),
            // What Replace keeps and replaces is its choice's own help line (ruling M8).
            Self::Manifest {
                package, problem, ..
            } => outside(&manifest_message(package, problem))
                .unwrap_or(crate::sentence!("The package manifest cannot be used.")),
            Self::Unavailable {
                message,
                it_was,
                used_by,
                reference,
            } => {
                let mut words =
                    outside(message).unwrap_or(crate::sentence!("This package is not available."));
                if let Some(folder) = it_was {
                    words = words.then(crate::sentence!("It was in {}/.", folder));
                }
                if let Some(used_by) = used_by {
                    words = words.then((*used_by).clone());
                }
                match reference {
                    Some(reference) => {
                        words.then(crate::sentence!("Package reference: {}.", reference))
                    }
                    None => words,
                }
            }
            Self::LeftWithout(words) | Self::NotApplied(words) => (*words).clone(),
        }
    }
}

/// A recovery can replace only the registration the DM saw. Its Undo keeps
/// the original result ticket until the settings write succeeds.
enum PackageChange {
    Recover {
        module: Module,
        previous: Option<Module>,
    },
    Undo {
        ticket: design::outcome::Ticket,
        module: Module,
        previous: Option<Module>,
    },
}

#[derive(Default)]
pub struct CampaignContent {
    draft_editor: splat_content::recovery::Editor,
    repair_checkpoint: Vec<design::text_draft::DraftKey>,
    review_checkpoint: BTreeSet<String>,
    /// The unavailable packages whose Technical details are open, by their reference.
    details: BTreeSet<String>,
    user_pages: std::collections::HashMap<Uuid, usize>,
    /// The page's kept results, each with the order its action took (newest first) and what
    /// its action left (`Payload`): the one owner of each result's words and Undo.
    results: design::Results<PageOwner, PageKept>,
    /// How often the page prepared a package removal's words: once per removal.
    removal_text_preparations: usize,
    reconcile: Reconcile,
    active: Option<Campaign>,
    pending: Option<mpsc::Receiver<Loaded>>,
    snapshot: Option<Snapshot>,
    saved_selections: Arc<Vec<PackageSelection>>,
    module: Option<Uuid>,
    dependencies: bool,
    search: String,
    pub open_lookup: Option<Uuid>,
    pub open_run_settings: bool,
    package_change: Option<PackageChange>,
    checked_registrations: Option<design::memo::Revision>,
    /// Issue #509: this frame wrote the open campaign's package choices (Save selections,
    /// Remove from this campaign, Undo of a removal). Campaign.md written again from Splat's copy,
    /// and its Undo, recover the file and reload this page only, as before.
    /// The app takes it after the page (`Splat::route`) and reads Lookup and Encounters again,
    /// so their searches follow what the campaign uses now.
    pub choices_written: bool,
    error: Option<String>,
    /// The newest failure or warning leads the footer (ruling Q-x). See [`Answer`].
    answer: Option<Answer>,
    disabled_selections: Arc<std::collections::BTreeMap<Uuid, Selection>>,
    refresh_pending: bool,
    /// What the campaign's notes use, for the package questions. See [`Uses`].
    uses: Uses,
    repairs: Vec<Repair>,
    /// How often a frame checked a repair draft again. Only an edit, Discard or Undo discard does.
    repair_checks: usize,
    /// The next stamp for a repair's Discard. Round 26: one result per repair, so a second
    /// repair's Discard keeps the first one's Undo.
    repair_stamp: u64,
}
/// The last action's failure or warning leads the footer while its cause stands.
/// The next action or a change of campaign ends it. A reload clears failures
/// but keeps a completed write's warning through the refresh it requested.
struct Answer {
    campaign: Uuid,
    cause: Cause,
    words: String,
}

/// The last action's answer in the `active` campaign.
fn answer_in(active: &Option<Campaign>, cause: Cause, words: String) -> Option<Answer> {
    Some(Answer {
        campaign: active.as_ref().map_or(Uuid::nil(), |active| active.id),
        cause,
        words,
    })
}

enum Cause {
    /// A folder pick that Splat refused (`Find the folder…`, `Register it again`): the folder
    /// holds another package, or none. The package, by its reference's label (as `details`
    /// keeps it).
    Refused { package: String },
    /// An Undo, a write or a removal that failed.
    Failed,
    /// A completed write, still shown after the refresh it requested.
    Unsynced,
    /// A repair's Save that failed, by the repair's path; the repair keeps the failure as its
    /// state, and the footer says it here while this is the newest answer.
    NotSaved { path: String },
}

struct RemovedPackage {
    /// The removed package's name, for its Undo (`Undo remove <name>`).
    name: String,
    /// The result's words, prepared once when the removal succeeds.
    words: design::outcome::Sentence,
    /// The warning's words after the result's, when encounters lose creatures; prepared with
    /// `words`.
    warning: Option<design::outcome::Sentence>,
    before: Vec<PackageSelection>,
    after: Vec<PackageSelection>,
    users: Arc<Usage>,
}

/// A folder recovery must keep the selected package's identity. `name` is the package the DM
/// looks for, as the campaign names it.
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
        // The fault first, then what to do, and both things by name.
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

#[cfg(test)]
thread_local! {
    static FOLDER_WALKS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
}

fn relocated_package(module: &Module, registered: &[Module]) -> Option<Module> {
    #[cfg(test)]
    FOLDER_WALKS.with(|walks| walks.set(walks.get() + 1));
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

/// The campaign notes that use a package's entries (`PackageSelection::campaign_users`: a
/// reference field, a link or an embed), in words: `Bridge Ambush and Shrine of Cinders use its
/// entries.` Before a removal (`now` false) or after it. When Splat cannot see all the entries
/// (a package it cannot find and never saw), the words say so: never that nothing uses them.
/// None when no note uses them. The one wording for the unavailable package's message, the
/// package list and the removal's warning.
pub fn users_words(users: &PackageUsers, now: bool) -> Option<design::outcome::Sentence> {
    let names: Vec<_> = users
        .notes
        .iter()
        .take(3)
        .map(|(_, name)| name.as_str())
        .collect();
    let names = if users.notes.len() > 3 {
        format!("{} and {} more", names.join(", "), users.notes.len() - 3)
    } else {
        design::and_list(&names)
    };
    let known = match (users.notes.len(), now) {
        (0, _) => None,
        (1, false) => Some(crate::sentence!("{} uses its entries.", names)),
        (_, false) => Some(crate::sentence!("{} use its entries.", names)),
        (1, true) => Some(crate::sentence!(
            "{} now uses entries Splat cannot find.",
            names
        )),
        (_, true) => Some(crate::sentence!(
            "{} now use entries Splat cannot find.",
            names
        )),
    };
    let known = match (known, unknown_words(users, now)) {
        (Some(known), Some(unknown)) => Some(known.then(unknown)),
        (known, unknown) => known.or(unknown),
    };
    if !users.partial {
        return known;
    }
    let unknown = match (known.is_some(), now) {
        (false, false) => {
            crate::sentence!(
                "Splat cannot see its entries, so it cannot tell which notes use them."
            )
        }
        (false, true) => {
            crate::sentence!("Splat cannot tell which notes now use entries it cannot find.")
        }
        (true, _) => crate::sentence!("Other notes may use them too."),
    };
    Some(known.map_or(unknown.clone(), |known| known.then(unknown)))
}

/// The files whose requirements Splat cannot read, in words: `Splat cannot read what Old Wolf.md
/// needs, so it may use them.` None when there are none.
fn unknown_words(users: &PackageUsers, now: bool) -> Option<design::outcome::Sentence> {
    let names = design::and_list(
        &users
            .unknown
            .iter()
            .take(3)
            .map(|path| path.rsplit('/').next().unwrap_or(path))
            .collect::<Vec<_>>(),
    );
    let names = if users.unknown.len() > 3 {
        format!("{names} and {} more", users.unknown.len() - 3)
    } else {
        names
    };
    Some(match (users.unknown.len(), now) {
        (0, _) => return None,
        (1, false) => crate::sentence!(
            "Splat cannot read what {} needs, so it may use them.",
            names
        ),
        (_, false) => crate::sentence!(
            "Splat cannot read what {} need, so they may use them.",
            names
        ),
        (1, true) => crate::sentence!(
            "Splat cannot read what {} needs, so it may now use entries Splat cannot find.",
            names
        ),
        (_, true) => crate::sentence!(
            "Splat cannot read what {} need, so they may now use entries Splat cannot find.",
            names
        ),
    })
}

/// A package removal's result words, and the warning's words when the removal leaves campaign
/// notes using its entries. Round 27 FE5: the result is a success sentence in every case; the
/// warning follows it. Prepared once, when the removal succeeds.
fn removal_words(
    name: &str,
    users: &PackageUsers,
) -> (design::outcome::Sentence, Option<design::outcome::Sentence>) {
    let warning = users_words(users, true);
    (
        crate::sentence!("Removed “{}” from this campaign.", name),
        warning,
    )
}

/// Words from outside the app (a writer's reason, a file name) end with an end mark.
fn ended(words: &str) -> String {
    let words = words.trim();
    if words.ends_with(['.', '?', '!']) {
        words.to_owned()
    } else {
        format!("{words}.")
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times an Apply's report was worded (tests).
    pub static APPLIED_WORDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The words of an Apply, from its outcomes: what was applied (only a move or a removal counts,
/// and an archive is named by the distinct archives made), and, apart, one sentence per kind of
/// outcome that was not, in one order.
#[allow(
    clippy::disallowed_methods,
    reason = "an Apply result quotes the writer’s reasons and the names of the DM’s files"
)]
fn applied_words(
    applied: &Applied,
) -> (
    Option<design::outcome::Sentence>,
    Option<design::outcome::Sentence>,
) {
    use design::outcome::Sentence;
    #[cfg(any(test, feature = "test-support"))]
    APPLIED_WORDINGS.with(|count| count.set(count.get() + 1));
    let file = |path: &std::path::Path| {
        path.file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    };
    let mut done: Vec<Sentence> = Vec::new();
    let mut left: Vec<Sentence> = Vec::new();
    let count = applied.done();
    let archives: BTreeSet<&std::path::Path> = applied
        .lines()
        .iter()
        .flat_map(|line| match &line.outcome {
            Outcome::Moved { archived, .. } => archived.iter().collect::<Vec<_>>(),
            Outcome::Removed { archived } => archived.iter().collect(),
            _ => Vec::new(),
        })
        .map(std::path::PathBuf::as_path)
        .collect();
    if count > 0 {
        done.push(crate::sentence!(
            "{} applied.",
            design::count(count, "change", "changes")
        ));
        match archives.len() {
            0 => {}
            1 => done.push(crate::sentence!(
                "The old note is archived beside its path."
            )),
            _ => done.push(crate::sentence!(
                "The old notes are archived beside their paths."
            )),
        }
    }
    let name = |line: &campaign_package::Line| line.proposal.name.clone();
    for line in applied.lines() {
        if let Outcome::Moved {
            kept: Some(reason), ..
        } = &line.outcome
        {
            left.extend(Sentence::outside(format!(
                "{} moved. Its old note stays: {}",
                name(line),
                ended(reason)
            )));
        }
    }
    for line in applied.lines() {
        if let Outcome::Unfinished { left: step, error } = &line.outcome {
            let words = match step {
                Left::Sheets(sheets) => format!(
                    "{} moved, but {} must be saved again: {} Fix the problem and select Apply again.",
                    name(line),
                    design::and_list(sheets),
                    ended(error)
                ),
                Left::CleanUp => format!(
                    "{} moved, but its move is not finished: {} Fix the problem and select Apply again.",
                    name(line),
                    ended(error)
                ),
            };
            left.extend(Sentence::outside(words));
        }
    }
    let stale = applied
        .lines()
        .iter()
        .filter(|line| line.outcome == Outcome::Stale)
        .count();
    match stale {
        0 => {}
        1 => left.push(crate::sentence!(
            "1 change changed after the review and was not applied."
        )),
        _ => left.push(crate::sentence!(
            "{} changed after the review and were not applied.",
            design::count(stale, "change", "changes")
        )),
    }
    for line in applied.lines() {
        if let Outcome::NotDone {
            reason,
            added,
            archived,
        } = &line.outcome
        {
            left.extend(Sentence::outside(format!(
                "{} was not changed: {}",
                name(line),
                ended(reason)
            )));
            if let Some(added) = added {
                left.extend(Sentence::outside(format!(
                    "{} took its D&D Beyond data.",
                    file(added)
                )));
            }
            if let Some(archived) = archived {
                left.extend(Sentence::outside(format!(
                    "Its note is archived at {}.",
                    file(archived)
                )));
            }
        }
    }
    let joined = |said: Vec<Sentence>| said.into_iter().reduce(Sentence::then);
    let (done, left) = (joined(done), joined(left));
    // A report of nothing at all still says so, as a warning.
    let left = left.or_else(|| {
        done.is_none()
            .then_some(crate::sentence!("Nothing was applied."))
    });
    (done, left)
}

/// A faulty manifest's warning, in the page's footer.
fn manifest_message(package: &str, problem: &str) -> String {
    format!(
        "{package}: {problem}{}",
        if problem == crate::content_workspace::DELETED_MANIFEST {
            ""
        } else {
            ". Entries are still available."
        }
    )
}

/// A chosen package that is not available, and what Splat knows about where it went.
struct Unavailable {
    index: usize,
    selection: PackageSelection,
    registered: Option<Module>,
    known: Option<Module>,
    unregistered: bool,
    relocated: Option<Module>,
    message: String,
}

/// The page's package warnings, gathered once a frame (round 26 FD1).
#[derive(Default)]
struct PackageWarnings {
    unavailable: Vec<Unavailable>,
}

/// A whole package also chooses future additions. Locked entries are available
/// without being explicit choices, so keep their number separate.
fn package_count(ticked: usize, required: usize, total: usize, whole: bool) -> String {
    if whole {
        return if total == 0 {
            "Future additions included".to_owned()
        } else {
            format!("All chosen · {}", design::count(total, "entry", "entries"))
        };
    }
    if ticked == 0 {
        return if total == 0 {
            "None chosen".to_owned()
        } else {
            format!("None chosen · {}", design::count(total, "entry", "entries"))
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

/// Whether a package's faulty manifest is still on the disk: then it cannot be read, an error;
/// a deleted one is a warning. The Campaign message and the package row ask the same question.
fn manifest_on_disk(module: &Module, path: &str, problem: &str) -> bool {
    problem != crate::content_workspace::DELETED_MANIFEST && module.path.join(path).exists()
}

/// The mark that leads a package row's second line when its manifest has a fault: the fault's
/// icon, drawn in its tone, and the words its accessible name says in place of the icon. The
/// row is too narrow for the words beside the count; the message above names the fault.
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

/// A failed Undo, as the page's error: checked words first, so a path at the start of the
/// cause (`package.md changed on disk.`) keeps its spelling (`Sentence::outside` would make its
/// first letter a capital).
fn undo_failed(cause: &str) -> String {
    format!("Undo did not work: {}", cause.trim())
}

/// One kept result as the footer says it, from its own payload: its words, and its Undo. While a
/// draft waits, a manifest write's Undo is locked (`locked`): the write happened, so its words
/// stay. While an Apply or an Undo writes (`writing`), an Apply's Undo is locked.
#[allow(
    clippy::disallowed_methods,
    reason = "a manifest write’s words are the content workspace’s own (`ManifestWrite::message`)"
)]
fn outcome_of(
    payload: &Payload,
    locked: bool,
    writing: bool,
) -> design::outcome::KeptOutcome<ContentPress> {
    use design::outcome::{Done, KeptOutcome, Notice, Said, Sentence, UndoStep, Verb};
    let undo = |verb: Verb, object: &str| {
        UndoStep::of(verb, object.to_owned()).pressed_as(ContentPress::Undo)
    };
    let discarded = |name: &str| {
        KeptOutcome::Notice(
            Notice::new(design::outcome::discarded_draft(name)),
            undo(Verb::Discard, name),
        )
    };
    match payload {
        Payload::CampaignWrite(_) => Said::new(crate::sentence!("Campaign.md was written again."))
            .undo(undo(Verb::Write, "Campaign.md"))
            .into(),
        // One verb for the result and its Undo (M0003): `Watch recovered in packages/watch/.`,
        // its Undo told apart by the same folder.
        Payload::Recovered { module, .. } => Done::named(Verb::Recover, module.name.clone())
            .within(format!("{}/", folder_words(&module.path)))
            .undo(ContentPress::Undo)
            .into(),
        Payload::Package {
            name,
            action: PackageAction::Manual,
            ..
        } => Said::new(crate::sentence!(
            "{} now uses individual choices. Future additions are not included.",
            name
        ))
        .undo(undo(Verb::Change, name))
        .into(),
        Payload::Package { name, action, .. } => {
            let verb = if matches!(action, PackageAction::Whole) {
                Verb::Use
            } else {
                Verb::Clear
            };
            Done::named(verb, name.clone())
                .undo(ContentPress::Undo)
                .into()
        }
        Payload::Discarded { .. } => discarded("Package selections"),
        Payload::RepairDiscard { path, .. } => discarded(path.rsplit('/').next().unwrap_or(path)),
        Payload::ManifestWrite { name, write, .. } => Said::new(
            Sentence::outside(format!("{name}: {}", write.message()))
                .unwrap_or(crate::sentence!("The manifest was written again.")),
        )
        .undo(undo(Verb::Write, write.path()).locked_when(
            locked,
            crate::sentence!("Save or discard package selections first."),
        ))
        .into(),
        Payload::Removed(removed) => Said::new(removed.words.clone())
            .undo(undo(Verb::Remove, &removed.name))
            .into(),
        // The footer draws this line only when the Apply applied or wrote something
        // (`page_footer_with`). One that wrote has its Undo: it puts back every file it changed.
        Payload::Applied(report) => {
            const UNDO_APPLY: UndoStep = UndoStep::words("Undo apply");
            let undo = UNDO_APPLY.pressed_as(ContentPress::Undo);
            let undo = if writing {
                undo.blocked(crate::sentence!("Wait for the changes to finish."))
            } else {
                undo
            };
            // An Apply that wrote with no Undo says why, by the file, and shows no Undo.
            let with_why = |words: design::outcome::Sentence| match report.no_undo() {
                Some(why) => words.then(why),
                None => words,
            };
            match (&report.done, report.undoable()) {
                (Some(done), true) => Said::new(done.clone()).undo(undo).into(),
                (Some(done), false) => Said::new(with_why(done.clone())).into(),
                // Nothing counts as applied, but files changed (a move that did not finish):
                // the warning under it says what is left, and the Undo puts the files back.
                (None, true) => KeptOutcome::Notice(
                    Notice::new(crate::sentence!("Apply changed some files.")),
                    undo,
                ),
                (None, false) if report.applied.wrote() => {
                    Said::new(with_why(crate::sentence!("Apply changed some files."))).into()
                }
                (None, false) => Said::new(crate::sentence!("Nothing was applied.")).into(),
            }
        }
        // The footer draws no line for an Undo that put nothing back: its fault says it all.
        Payload::ApplyUndone { done, .. } => Said::new(
            done.clone()
                .unwrap_or_else(|| crate::sentence!("Apply not undone.")),
        )
        .into(),
    }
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
    /// The write and its result settle together. Return the changed folder
    /// so the other readers can follow the same registration change.
    pub fn apply_package_change(
        &mut self,
        campaigns: &mut Campaigns,
    ) -> Option<std::path::PathBuf> {
        use design::outcome::ByTicket;
        let result = match self.package_change.take()? {
            PackageChange::Recover { module, previous } => {
                campaigns
                    .restore_module(module.clone(), previous.as_ref())
                    .map(|()| {
                        let path = module.path.clone();
                        // Recovery in one campaign also replaces the registration in the others.
                        for campaign in campaigns.all() {
                            self.results.owner_changed(&PageOwner {
                                campaign: campaign.id,
                                kind: PageResult::Recovered(module.id),
                            });
                        }
                        new_result!(self, Payload::Recovered { module, previous });
                        path
                    })
            }
            PackageChange::Undo {
                ticket,
                module,
                previous,
            } => {
                let undo = self.results.undo_by(ticket, |_| {
                    if let Some(previous) = previous {
                        let path = previous.path.clone();
                        campaigns.restore_module(previous, Some(&module))?;
                        Ok(path)
                    } else {
                        campaigns.unregister_module(&module)?;
                        Ok(module.path)
                    }
                });
                match undo {
                    Ok((_, path)) => Ok(path),
                    Err(ByTicket::Failed(error)) => Err(error),
                    Err(ByTicket::Gone) => return None,
                }
            }
        };
        match result {
            Ok(path) => {
                self.refresh_pending = true;
                self.error = None;
                self.answer = None;
                Some(path)
            }
            Err(error) => {
                self.fail(Cause::Failed, error);
                None
            }
        }
    }

    /// An act failed: its words are the newest answer, first in the footer, in place of any
    /// older one.
    fn fail(&mut self, cause: Cause, words: String) {
        self.answer = answer_in(&self.active, cause, words);
    }

    /// A failed act of the page's content (write Campaign.md again, create the campaign folder):
    /// with no package list, the page's errors are its content (round 27 FB3), so the failure
    /// takes that place and ends an older answer; else it is the newest answer in the footer.
    fn fail_or_content(&mut self, words: String) {
        if self.errors_are_content() {
            self.error = Some(words);
            self.answer = None;
        } else {
            self.fail(Cause::Failed, words);
        }
    }
    /// How often a frame checked a repair draft again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn repair_checks(&self) -> usize {
        self.repair_checks
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.reconcile.pending.is_some()
    }

    /// Only the open Packages tab takes these reads in `prepare`. A test can
    /// hold an Apply open on purpose, so never wait for reconciliation here.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reading_packages(&self, campaigns: &Campaigns) -> bool {
        (self.loading() || self.uses.pending.is_some())
            && self.active.as_ref().is_some_and(|open| {
                campaigns
                    .active_campaign()
                    .is_some_and(|active| open.id == active.id && open.path == active.path)
            })
    }

    /// Simulate the background thread exiting without a first snapshot.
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

    /// Whether package selections differ from the last saved ones.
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

    /// The page wrote the open campaign's package choices: the check is due again, and the app
    /// reads Lookup and Encounters again (`choices_written`).
    fn wrote_choices(&mut self) {
        self.reconcile.checked_at = None;
        if let Some(campaign) = &self.active {
            end_results(&mut self.results, campaign.id, |payload| {
                matches!(payload, Payload::Package { .. })
            });
        }
        self.choices_written = true;
    }

    /// Runs on every frame, on any page, so the sidebar can say when the DM has moves to review.
    /// Returns true at completion only. Failed and partial changes must keep the window open.
    pub fn tick(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> bool {
        // Another page can replace a registration while this page is hidden.
        let revision = campaigns.module_positions().revision();
        if self.checked_registrations != Some(revision) {
            self.checked_registrations = Some(revision);
            for campaign in campaigns.all() {
                end_results(&mut self.results, campaign.id, |payload| {
                    matches!(payload, Payload::Recovered { module, .. }
                        if campaigns.registered_module(module.id) != Some(module))
                });
            }
        }
        let active = campaigns.active_campaign();
        let applied = self.finish_check(active.as_ref().map(|campaign| campaign.id));
        // Round 26: a campaign change ends the Undos of the campaign that was open, at the
        // change, even while this page is hidden; a page reload is not the only end.
        self.forget_discards_of_other_campaigns(active.as_ref());
        if !cfg!(any(test, feature = "test-support"))
            && let Some(active) = active
            && self.check_due(active.id)
        {
            self.start_check(ctx, campaigns, active, None);
        }
        applied
    }

    /// The one place that changes the check's campaign. Its stored data (proposals, declined
    /// choices, error, the time of the last check) belongs to that campaign and ends when the
    /// owner changes, whether or not a check is running.
    fn set_check_owner(&mut self, owner: Option<Uuid>) {
        if self.reconcile.campaign != owner {
            self.reconcile.latest = LastCheck::Empty;
            self.reconcile.declined.clear();
            self.reconcile.checked_at = None;
        }
        self.reconcile.campaign = owner;
    }

    /// An Apply's report comes in, as `finish_check` takes one, with no new check (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn show_applied(&mut self, applied: Applied) {
        new_result!(self, Payload::Applied(AppliedReport::of(applied)));
    }

    /// An Apply that runs until the test lets it finish (`HeldApply::finish`), for `campaign`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_apply(&mut self, campaign: Uuid) -> HeldApply {
        self.set_check_owner(Some(campaign));
        HeldApply(self.reconcile.begin(true))
    }

    /// An Apply runs: its writes are under way, so the campaign switch waits for it
    /// (`Splat::blocked_switch`) and it is never cancelled.
    pub fn applying(&self) -> bool {
        self.reconcile
            .pending
            .as_ref()
            .is_some_and(|check| check.writing)
    }

    /// Whether `tick` starts a check for the app's campaign `active`: none is running, and the
    /// last one was for another campaign or is old.
    fn check_due(&self, active: Uuid) -> bool {
        let due = self.reconcile.campaign != Some(active)
            || self
                .reconcile
                .checked_at
                .is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        due && self.reconcile.pending.is_none()
    }
    /// Words for the sidebar, when the campaign package has something to review.
    pub fn review_detail(&self) -> Option<String> {
        let LastCheck::Changes(changes) = &self.reconcile.latest else {
            return None;
        };
        let count = changes.available;
        (count > 0).then(|| design::count(count, "to review", "to review"))
    }
    /// The check (and its Apply) that `start_check` started, when it completes. It belongs to the
    /// campaign that started it (`reconcile.campaign`); a completion after the DM opened another
    /// campaign (`active`) is dropped whole, its proposals, its result and its failure, so it is
    /// never shown in the other campaign; the next check runs for the campaign open then.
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
            // Not this campaign's: the check is due again for the one open now.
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
            // The report stays through the reload it asks for: a kept page result.
            FinishedAct::Applied(Ok(applied)) => {
                let report = AppliedReport::of(applied);
                let clean = report.applied.lines().is_empty()
                    || (report.left.is_none() && report.no_undo().is_none());
                new_result!(self, Payload::Applied(report));
                self.refresh_pending = !self.dirty();
                clean
            }
            // The DM's Apply failed: the newest answer (ruling Q-x), in the campaign that
            // started it.
            FinishedAct::Applied(Err(error)) => {
                self.answer = Some(Answer {
                    campaign: owner.unwrap_or(Uuid::nil()),
                    cause: Cause::Failed,
                    words: error,
                });
                false
            }
            FinishedAct::Undone(report, undone) => {
                let clean = matches!(&undone, Undone::Done { faults, kept } if faults.is_empty() && kept.is_empty());
                self.undo_done(report, undone);
                clean
            }
            FinishedAct::Review => false,
        };
        clean && !matches!(self.reconcile.latest, LastCheck::Failed(_))
    }

    /// An Apply's Undo is done (`Act::Undo`). Its outcome is one kept result, in the Apply's
    /// place, with its fault inside it; nothing of it goes to the page's answer. When it put the
    /// files back, the page reads them again and says which archives stay. A file that changed
    /// since the Apply, a note that another note needs, or a rollback that needs repair ends the
    /// Undo with its reason: it would only refuse again. A refusal of the system changed
    /// nothing: the Apply's result comes back with its Undo, and the refusal under it.
    fn undo_done(&mut self, mut report: AppliedReport, undone: Undone) {
        let failed = |words: String| Payload::ApplyUndone {
            done: None,
            fault: Some(format!(
                "{} Review the affected notes before making another change.",
                undo_failed(&words)
            )),
        };
        let payload = match undone {
            Undone::Done { kept, faults } => {
                let mut words = crate::sentence!("Apply undone.");
                for path in &kept {
                    words = words.then(crate::sentence!(
                        "Splat kept {}: it changed since the Apply.",
                        file_name(path)
                    ));
                }
                self.refresh_pending = !self.dirty();
                Payload::ApplyUndone {
                    done: Some(words),
                    fault: (!faults.is_empty()).then(|| faults.join(" ")),
                }
            }
            Undone::Changed { path, refusal } => failed(refusal.words(&path)),
            Undone::NotKnown { path, .. } => failed(format!(
                "Splat does not know what {} held before the Apply.",
                file_name(&path)
            )),
            Undone::Needed { note, user } => failed(format!(
                "{user} needs {}, which the Undo would remove.",
                file_name(&note)
            )),
            Undone::NeedsRepair(words) => {
                self.refresh_pending = !self.dirty();
                failed(words)
            }
            Undone::Refused(words) => {
                report.undo_refused = Some(format!(
                    "{} Check the file and try Undo again.",
                    undo_failed(&words)
                ));
                Payload::Applied(report)
            }
        };
        new_result!(self, payload);
    }
    /// With `act`, carries out the DM's Apply (the proposals the DM reviewed, which Apply runs
    /// only if a fresh check gives equal ones) or an Apply's Undo first. The check itself
    /// changes nothing.
    fn start_check(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        campaign: Campaign,
        act: Option<Act>,
    ) {
        self.set_check_owner(Some(campaign.id));
        let tx = self.reconcile.begin(act.is_some());
        let modules = campaigns.modules().to_vec();
        let ctx = ctx.waker();
        std::thread::spawn(move || {
            // Every end of the worker wakes the window, also an unwind that never sends: the
            // frame then reads the result or the closed channel, and a waiting close goes on.
            struct Wake(crate::state_context::Waker);
            impl Drop for Wake {
                fn drop(&mut self) {
                    self.0.request_repaint();
                }
            }
            let _wake = Wake(ctx);
            let destinations = crate::content_workspace::destinations(&campaign.path, &modules);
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
                        campaign_package::apply(&campaign.path, &destinations, records, &reviewed)
                    }))
                }
                Some(Act::Undo(report)) => {
                    let done = report.applied.undo();
                    FinishedAct::Undone(report, done)
                }
                None => FinishedAct::Review,
            };
            let proposals = records.and_then(|records| {
                campaign_package::check(&campaign.path, &destinations, &records)
            });
            let _ = tx.send(Checked { change, proposals });
        });
    }
    pub fn refresh_destination(&mut self, root: &std::path::Path) {
        // A package write can also save this campaign's selection (Use in this campaign).
        if !self.dirty() && self.active.is_some() {
            self.refresh_pending = true;
        } else if self
            .active
            .as_ref()
            .is_some_and(|campaign| campaign.path == root)
        {
            // Settings and package choices share one file. A change to that file
            // needs a fresh baseline, even while an editor holds a draft. For an
            // ordinary note change only refresh what the notes use.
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
    /// Discarded work belongs to its campaign. Undo must not save it into another: a change of
    /// campaign ends the open campaign's discards, removal and Campaign.md write.
    fn forget_discards_of_other_campaigns(&mut self, campaign: Option<&Campaign>) {
        // A failed answer is the answer to an act in its campaign: a change of campaign ends it.
        if self
            .answer
            .as_ref()
            .is_some_and(|answer| campaign.is_none_or(|campaign| campaign.id != answer.campaign))
        {
            self.answer = None;
        }
        // Two owners: the loaded page's campaign (`self.active`, set by `reload`, which stays while
        // the page is hidden) and the running check's campaign (`reconcile.campaign`, set by
        // `start_check`). A check (or an Apply) still running is cancelled only when the app's
        // campaign is not ITS campaign: once per change, also when the DM comes back before it
        // completes (A -> B -> A); a check started for the app's campaign is never cancelled.
        // The check's stored data (its proposals, declined choices, error and time) is its
        // campaign's too: it ends with it, also when no check runs any more. A running Apply is
        // never cancelled: the campaign switch waits for it (`applying`, the switch lock).
        if !self.applying()
            && self.reconcile.campaign.is_some()
            && campaign.map(|campaign| campaign.id) != self.reconcile.campaign
        {
            self.reconcile.pending = None;
            self.set_check_owner(None);
        }
        if let Some(old) = &self.active
            && campaign.is_none_or(|campaign| campaign.id != old.id)
        {
            end_results(&mut self.results, old.id, |payload| {
                matches!(
                    payload,
                    Payload::Discarded { .. }
                        | Payload::Package { .. }
                        | Payload::RepairDiscard { .. }
                        | Payload::Removed(_)
                        | Payload::CampaignWrite(_)
                        // An Apply's report is its campaign's: leaving it ends the report,
                        // and the outcome of its Undo.
                        | Payload::Applied(_)
                        | Payload::ApplyUndone { .. }
                )
            });
        }
    }
    /// Undo package removal checks the package choices only. If the file's choices changed since
    /// the removal, that Undo would refuse: the result and its Undo go. Only the removal of the
    /// file's own campaign is judged.
    fn forget_changed_removal(&mut self, document: &crate::content_workspace::CampaignDocument) {
        end_results(
            &mut self.results,
            document.campaign.id,
            |payload| matches!(payload, Payload::Removed(removed) if removed.after != document.selections),
        );
    }
    /// `Undo discard` of the package choices belongs to Campaign.md as it was. When the file goes
    /// missing or changes on disk, the discarded draft and its Undo go.
    fn forget_discard_of_changed_file(
        &mut self,
        campaign: Uuid,
        loaded: Result<&CampaignDocument, &String>,
    ) {
        end_results(&mut self.results, campaign, |payload| {
            let Payload::Discarded { file, baseline, .. } = payload else {
                return false;
            };
            match loaded {
                Ok(document) => {
                    document.campaign.path.join(&document.path) != *file
                        || document.baseline != *baseline
                }
                Err(_) => FileState::read(file, baseline.as_deref().map(str::as_bytes))
                    .changed_file()
                    .is_some(),
            }
        });
    }
    /// A plain result's state went (a new draft, a reload): its line goes.
    fn end_plain(&mut self, plain: PageResult) {
        if let Some(active) = &self.active {
            end_results(&mut self.results, active.id, |payload| {
                payload.kind() == plain
            });
        }
    }
    pub fn end_superseded(&mut self) {
        self.results.end_unreachable(|kept| match &kept.payload {
            Payload::CampaignWrite(write) | Payload::ManifestWrite { write, .. } => {
                !write.act().superseded()
            }
            _ => true,
        });
    }

    fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns, campaign: Campaign) {
        self.forget_discards_of_other_campaigns(Some(&campaign));
        // A write whose file changed since is stale: its Undo would only refuse. A switch back
        // to a campaign reloads it, so its own writes are checked here.
        end_results(&mut self.results, campaign.id, |payload| match payload {
            Payload::CampaignWrite(write) | Payload::ManifestWrite { write, .. } => {
                !write.on_disk()
            }
            _ => false,
        });
        self.refresh_pending = false;
        self.reconcile.checked_at = None;
        if self.active.as_ref().is_none_or(|old| old.id != campaign.id) {
            self.search.clear();
            self.module = None;
        }
        self.disabled_selections = Arc::default();
        end_results(&mut self.results, campaign.id, |payload| {
            matches!(payload, Payload::Package { .. })
        });
        self.repairs.clear();
        self.active = Some(campaign.clone());
        self.snapshot = None;
        self.error = None;
        self.answer = self
            .answer
            .take()
            .filter(|answer| matches!(answer.cause, Cause::Unsynced));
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

    /// A load that came in: its repairs, its snapshot or its error (`show`'s step).
    fn take_load(&mut self, campaigns: &Campaigns, active: &Campaign) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((mut repairs, result)) => {
                    self.pending = None;
                    // A repair can start a fresh read while another editor still holds a
                    // draft. Keep its original bytes for the checked write, even if a sync
                    // has since repaired or removed its file.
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
                    // A partial folder read can omit a repair. Check its own file before
                    // dropping the only copy of the discarded words.
                    let campaign = active.id;
                    end_results(&mut self.results, campaign, |payload| {
                        let Payload::RepairDiscard { path, baseline, .. } = payload else {
                            return false;
                        };
                        match by_path.get(path) {
                            Some(&at) => self.repairs[at].baseline.as_str() != baseline,
                            None => {
                                FileState::read(&active.path.join(path), Some(baseline.as_bytes()))
                                    .changed_file()
                                    .is_some()
                            }
                        }
                    });
                    self.forget_discard_of_changed_file(
                        campaign,
                        result.as_ref().map(|s| &*s.document),
                    );
                    match result {
                        Ok(mut snapshot) => {
                            self.error = None;
                            self.uses.loaded(&snapshot);
                            self.user_pages.clear();
                            campaigns.remember_campaign_document(&snapshot.document);
                            let saved = snapshot.document.choices.base().clone();
                            if self.saved_selections != saved {
                                end_results(&mut self.results, campaign, |payload| {
                                    matches!(payload, Payload::Package { .. })
                                });
                            }
                            self.forget_changed_removal(&snapshot.document);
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
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Loading stopped. Try again.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// The page's one message footer (round 26), made before the body. Ruling Q-x: the answer to
    /// the DM's last act comes first. So the newest failed answer (`Answer`) leads, then the kept
    /// results (one with a live Undo first, newest first, as the store's orders say), the
    /// warning about encounters a removal left without creatures, each repair's failed Save or
    /// refusal, the page's errors, and last the package faults, which come from the files and
    /// not from an act. Each keeps its owner and end event: a repair's message names its file
    /// and ends with that repair's state; a kept result lives while its state does (`live`) and
    /// in its own campaign only.
    #[allow(
        clippy::disallowed_methods,
        reason = "ruling Q-x: the answer to the DM’s last act leads the footer (`Ban::Answer`)"
    )]
    fn page_footer_with<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        campaigns: &Campaigns,
        active: &Campaign,
    ) -> design::outcome::Messages<'f, ContentPress> {
        use design::outcome::{Choice, FaultMessage, MessageChoice};
        let mut messages = design::outcome::Messages::new();
        let locked = self.dirty();
        let warnings = self.package_warnings_of(campaigns);
        // Ruling Q-x: the newest failed answer first, while its cause stands. A repair's failure
        // shown here is not said again below.
        let answer = self.answer.as_ref().filter(|answer| {
            answer.campaign == active.id
                && match &answer.cause {
                    Cause::Refused { package } => warnings
                        .unavailable
                        .iter()
                        .any(|missing| missing.selection.package.label() == *package),
                    Cause::Failed | Cause::Unsynced => true,
                    Cause::NotSaved { path } => self.repairs.iter().any(|repair| {
                        &repair.path == path && repair.failure.as_ref() == Some(&answer.words)
                    }),
                }
        });
        let first_failure = answer.and_then(|answer| match &answer.cause {
            Cause::NotSaved { path } => Some(path.as_str()),
            _ => None,
        });
        if let Some(answer) = answer {
            let fault = match &answer.cause {
                Cause::NotSaved { path } => FaultMessage::new(&ContentFault::RepairNotSaved {
                    path,
                    cause: &answer.words,
                }),
                Cause::Unsynced => FaultMessage::new(&ContentFault::Unsynced(&answer.words)),
                Cause::Refused { .. } | Cause::Failed => {
                    FaultMessage::new(&ContentFault::Error(&answer.words))
                }
            };
            // The one counted use (`Ban::Answer`, exactly one call).
            messages.answer(fault);
        }
        for shown in self.results.newest_first(&active.id) {
            // An Apply that applied and wrote nothing, and an Undo that put nothing back, have
            // no line: the warning under it says it all.
            if matches!(&shown.value().payload,
                Payload::Applied(report) if report.done.is_none() && !report.applied.wrote())
                || matches!(
                    &shown.value().payload,
                    Payload::ApplyUndone { done: None, .. }
                )
            {
                continue;
            }
            let writing = self.applying();
            let line = shown.outcome(frame, |kept| outcome_of(&kept.payload, locked, writing));
            messages.kept(line);
        }
        // Show current load and check failures before the previous Apply’s long report.
        // Without a package list these errors are the page content.
        if !self.errors_are_content() {
            if let Some(error) = &self.error {
                // One cause, one message: a missing Campaign.md says what Splat can write and
                // offers it on the same line.
                if error.contains(MISSING_CAMPAIGN) {
                    let (preview, action) = campaigns.campaign_write_preview(active);
                    messages.outcome(
                        FaultMessage::new(&ContentFault::MissingCampaign(&preview)).choice(
                            Choice::new(MessageChoice::Choice(action), ContentPress::WriteCampaign),
                        ),
                    );
                } else {
                    messages.outcome(FaultMessage::new(&ContentFault::Error(error)));
                }
            }
            if let LastCheck::Failed(error) = &self.reconcile.latest {
                messages.outcome(FaultMessage::new(&ContentFault::Error(error)));
            }
        }
        // What the last Apply did not do, under its result, for as long as that result lives.
        if let Some(left) =
            applied_of(&self.results, active.id).and_then(|report| report.left.as_ref())
        {
            messages.outcome(FaultMessage::new(&ContentFault::NotApplied(left)));
        }
        // What went wrong in the Apply's Undo: inside the one result of the Apply's slot, and
        // it ends with that result.
        if let Some(fault) = self
            .results
            .get(&PageOwner {
                campaign: active.id,
                kind: PageResult::Applied,
            })
            .and_then(|shown| match &shown.value().payload {
                Payload::Applied(report) => report.undo_refused.as_deref(),
                Payload::ApplyUndone { fault, .. } => fault.as_deref(),
                _ => None,
            })
        {
            messages.outcome(FaultMessage::new(&ContentFault::Error(fault)));
        }
        // Round 27 FE5: the encounters a removal leaves without creatures, each a way to open it.
        if let Some((removed, warning)) = self
            .removal(active.id)
            .and_then(|removed| removed.warning.as_ref().map(|warning| (removed, warning)))
        {
            let fault = FaultMessage::new(&ContentFault::LeftWithout(warning));
            let fault = self.user_actions(fault, &removed.users);
            messages.outcome(fault);
        }
        // A failed write names its file. Validation is shown beside the affected editor.
        for repair in &self.repairs {
            if let Some(failure) = repair
                .failure
                .as_ref()
                .filter(|_| first_failure != Some(repair.path.as_str()))
            {
                messages.outcome(FaultMessage::new(&ContentFault::RepairNotSaved {
                    path: &repair.path,
                    cause: failure,
                }));
            }
        }
        // The package faults come from the files, not from an act: after every answer.
        self.package_messages(&mut messages, campaigns, &warnings.unavailable);
        messages
    }

    /// The package list cannot show: no load is waiting and none gave a snapshot (a missing
    /// Campaign.md, a load that failed). Then the page's errors are its content.
    pub fn errors_are_content(&self) -> bool {
        self.snapshot.is_none() && self.pending.is_none()
    }

    /// The removal result of `campaign`, if it has one.
    fn removal(&self, campaign: Uuid) -> Option<&RemovedPackage> {
        removal_of(&self.results, campaign)
    }

    /// Act on a press in the page's footer. An Undo acts on the result its line showed, by its
    /// ticket, with that result's own payload: a result that a newer one replaced is gone, and
    /// nothing happens. A failed Undo keeps its result and its Undo, with the failure in the
    /// page's errors.
    fn press_result(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        pressed: Option<design::outcome::Press<ContentPress>>,
    ) {
        let Some(press) = pressed else {
            return;
        };
        let design::outcome::Press { id, ticket } = press;
        match (id, ticket) {
            (ContentPress::Undo, Some(ticket)) => {
                // A failed Undo keeps its result and its Undo; its failure is the footer's answer
                // (`Messages::answer`), first in the footer.
                let mut results = std::mem::take(&mut self.results);
                let _ = results.undo_with_ticket(ticket, |kept, ticket| {
                    self.undo_result(ctx, campaigns, &kept.payload, ticket)
                });
                self.results = results;
            }
            // An encounter opens in Lookup by its id, whatever the page holds now.
            (ContentPress::OpenEntry(id), _) => self.open_lookup = Some(id),
            (ContentPress::Users(id, start), _) => {
                self.user_pages.insert(id, start);
            }
            (ContentPress::Undo, None) | (ContentPress::WriteCampaign, _) => {}
            (press, _) => self.package_press(ctx, campaigns, press),
        }
    }

    fn snapshot_for_undo(&mut self) -> Result<&mut Snapshot, ()> {
        self.snapshot.as_mut().ok_or_else(|| {
            let reason = self
                .error
                .clone()
                .unwrap_or_else(|| "Wait for the campaign to load before undoing.".into());
            self.answer = answer_in(&self.active, Cause::Failed, reason);
        })
    }

    /// Undo one result with its own payload: `Ok` when it worked (the store then drops it),
    /// `Err` when it failed (the failure is in the page's errors, and the result and its Undo
    /// stay). An Apply's Undo runs on the check's worker (`Act::Undo`): its result leaves the
    /// store now, and comes back if the system refuses (`finish_check`).
    fn undo_result(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        payload: &Payload,
        ticket: design::outcome::Ticket,
    ) -> Result<(), ()> {
        match payload {
            Payload::CampaignWrite(write) | Payload::ManifestWrite { write, .. } => {
                match write.undo() {
                    Ok((_, warning)) => {
                        self.manifest_changed(warning);
                        return Ok(());
                    }
                    Err(error) => {
                        self.fail(Cause::Failed, undo_failed(&error));
                        return Err(());
                    }
                }
            }
            Payload::Recovered { module, previous } => {
                // Keep the result until the settings write succeeds.
                self.package_change = Some(PackageChange::Undo {
                    ticket,
                    module: module.clone(),
                    previous: previous.clone(),
                });
                return Err(());
            }
            Payload::RepairDiscard {
                path,
                baseline,
                text,
                ..
            } => {
                let active = self.active.as_ref().ok_or(())?;
                if let Err(error) =
                    FileState::read(&active.path.join(path), Some(baseline.as_bytes()))
                        .verify(FileAction::Edit(path))
                {
                    self.fail(Cause::Failed, undo_failed(&error));
                    return Err(());
                }
                let Some(repair) = self.repairs.iter_mut().find(|r| &r.path == path) else {
                    self.fail(Cause::Failed, format!("Reload {path} before undoing."));
                    return Err(());
                };
                let _ = repair.draft.replace(text.clone());
                repair.draft_changed(active, &mut self.repair_checks);
            }
            Payload::Package { module, before, .. } => {
                let snapshot = self.snapshot_for_undo()?;
                let mut selections = snapshot.document.ordered();
                selections.retain(|item| {
                    snapshot.catalogue.resolve_ref(&item.package).ok() != Some(*module)
                });
                if let Some((at, selection)) = before {
                    selections.insert((*at).min(selections.len()), selection.clone());
                }
                snapshot.document.replace(&snapshot.catalogue, selections);
            }
            Payload::Discarded {
                file,
                baseline,
                selections,
                conflicting_choices,
            } => {
                if let Err(error) = FileState::read(file, baseline.as_deref().map(str::as_bytes))
                    .verify(FileAction::Write)
                {
                    self.fail(Cause::Failed, undo_failed(&error));
                    return Err(());
                }
                let snapshot = self.snapshot_for_undo()?;
                snapshot
                    .document
                    .replace(&snapshot.catalogue, selections.clone());
                snapshot.conflicting_choices.clone_from(conflicting_choices);
            }
            Payload::Removed(removed) => {
                let snapshot = self.snapshot_for_undo()?;
                let document = &mut snapshot.document;
                if document.changed() || document.selections != removed.after {
                    self.fail(
                        Cause::Failed,
                        "Package selections changed. Review them here.".into(),
                    );
                    return Err(());
                }
                match document.save(&snapshot.catalogue, removed.before.clone()) {
                    Ok(()) => {
                        self.saved_selections = document.choices.base().clone();
                        self.wrote_choices();
                    }
                    Err(error) => {
                        self.fail(Cause::Failed, undo_failed(&error));
                        return Err(());
                    }
                }
            }
            Payload::Applied(report) => {
                // Its Undo is locked while an Apply or another Undo writes.
                let Some(active) = self.active.clone().filter(|_| !self.applying()) else {
                    return Err(());
                };
                self.start_check(ctx, campaigns, active, Some(Act::Undo(report.clone())));
            }
            Payload::ApplyUndone { .. } => {}
        }
        // The Undo worked: a newer answer than any failure before it, also its own failed try.
        self.answer = None;
        Ok(())
    }

    /// How often the page prepared a package removal's words.
    #[cfg(any(test, feature = "test-support"))]
    pub fn removal_text_preparations(&self) -> usize {
        self.removal_text_preparations
    }

    fn manifest_changed(&mut self, warning: Option<String>) {
        self.refresh_pending = true;
        self.answer = warning.and_then(|words| answer_in(&self.active, Cause::Unsynced, words));
    }

    /// Write Campaign.md again from the copy Splat last read.
    pub fn write_campaign_now(&mut self, campaigns: &Campaigns, active: &Campaign) {
        match campaigns.write_campaign_again(active) {
            Ok(write) => {
                let warning = write.act().warning().map(str::to_owned);
                new_result!(self, Payload::CampaignWrite(write));
                self.manifest_changed(warning);
            }
            Err(error) => self.fail_or_content(error),
        }
    }

    /// Save the package choices: `Save selections` or Ctrl+S, after the
    /// package list took the frame's input (issue #513), so a box ticked in the frame of the key
    /// is in the save. Only changed choices with no repair standing are saved, as Save's own
    /// lock says; else the key does nothing.
    pub fn save_now(&mut self) {
        if !self.save_bar().is_some_and(|bar| bar.state().can_save()) {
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
                end_results(&mut self.results, document.campaign.id, Payload::plain);
                self.answer = None;
                self.error = None;
                self.wrote_choices();
            }
            // Ruling Q-x: the newest answer, in place of an older one.
            Err(e) => self.answer = answer_in(&self.active, Cause::Failed, e),
        }
    }

    /// Round 26 FD1: the package warnings (a faulty manifest, a chosen package that is not
    /// available) sit in the page's footer, so none of them moves the package list. Gathered once
    /// a frame, for the footer's words and for drawing.
    fn package_warnings_of(&self, campaigns: &Campaigns) -> PackageWarnings {
        let Some(snapshot) = &self.snapshot else {
            return PackageWarnings::default();
        };
        let catalogue = &snapshot.catalogue;
        let unavailable = snapshot
            .document
            .choices
            .base()
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                catalogue
                    .resolve_ref(&s.package)
                    .ok()
                    .is_none_or(|id| !catalogue.modules.iter().any(|m| m.id == id))
            })
            .map(|(index, selection)| {
                let mut selection = PackageSelection {
                    name: selection.name.clone(),
                    package: selection.package.clone(),
                    selection: Selection::All,
                };
                let registered = campaigns
                    .modules()
                    .iter()
                    .find(|module| selection.package.id == Some(module.id))
                    .cloned();
                if let Some(module) = &registered {
                    selection.name = Some(snapshot.label(module.id));
                }
                let known = registered.clone().or_else(|| {
                    selection
                        .package
                        .id
                        .and_then(|id| campaigns.unregistered_module(id).cloned())
                });
                let unregistered = registered.is_none() && known.is_some();
                let relocated = known
                    .as_ref()
                    .and_then(|known| snapshot.moved.get(&known.id))
                    .cloned();
                let message = if let (Some(old), Some(moved)) = (&known, &relocated) {
                    format!(
                        "{} moved from {}/ to {}/.",
                        moved.name,
                        folder_words(&old.path),
                        folder_words(&moved.path)
                    )
                } else if unregistered {
                    format!("{} is not registered.", selection.display_name())
                } else {
                    selection.unavailable_message()
                };
                Unavailable {
                    index,
                    selection,
                    registered,
                    known,
                    unregistered,
                    relocated,
                    message,
                }
            })
            .collect();
        PackageWarnings { unavailable }
    }

    /// The package faults in the page's footer (round 26 FD1: so the package list keeps one y):
    /// each broken manifest and each chosen package that is not available, with its choices. A
    /// choice that writes waits for the page's unsaved changes (`locked_when`: its reason's room
    /// stays, so nothing moves).
    fn user_actions(
        &self,
        fault: design::outcome::FaultMessage<ContentPress>,
        users: &Usage,
    ) -> design::outcome::FaultMessage<ContentPress> {
        users.actions(
            fault,
            self.user_pages
                .get(&users.owner)
                .copied()
                .unwrap_or_default(),
        )
    }

    fn package_messages(
        &self,
        messages: &mut design::outcome::Messages<'_, ContentPress>,
        campaigns: &Campaigns,
        unavailable: &[Unavailable],
    ) {
        use design::outcome::{Choice, ChoiceKind, FaultMessage, MessageChoice};
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let catalogue = &snapshot.catalogue;
        let unsaved = self.dirty();
        let wait = || crate::sentence!("Save or discard package selections first.");
        for module in campaigns.modules() {
            let Some(problem) = catalogue.manifest_problems.get(&module.id) else {
                continue;
            };
            let path = &catalogue.entries[&module.id].entry.path;
            let exists = manifest_on_disk(module, path, problem);
            let fault = FaultMessage::new(&ContentFault::Manifest {
                package: &snapshot.label(module.id),
                problem,
                on_disk: exists,
            });
            let fault = if exists {
                fault
                    .choice(Choice::new(
                        MessageChoice::Choice("Open in Library"),
                        ContentPress::OpenManifest(module.id),
                    ))
                    .choice(
                        Choice::named_as(
                            ChoiceKind::Safe,
                            crate::choice!("Replace with a basic {}", path),
                            ContentPress::WriteManifest(module.id),
                        )
                        // What it keeps and replaces, in the Library's words (one owner).
                        .help(crate::library::manifest_replace_help(path))
                        .locked_when(unsaved, wait()),
                    )
            } else {
                fault.choice(
                    Choice::new(
                        MessageChoice::Choice("Write the manifest again"),
                        ContentPress::WriteManifest(module.id),
                    )
                    .locked_when(unsaved, wait()),
                )
            };
            messages.outcome(fault);
        }

        for Unavailable {
            index: i,
            selection,
            known,
            unregistered,
            relocated,
            message,
            ..
        } in unavailable
        {
            let it_was = known
                .as_ref()
                .filter(|_| relocated.is_none())
                .map(|known| folder_words(&known.path));
            let users = self
                .uses
                .of(&snapshot.document.choices.base()[*i], catalogue);
            let reference = selection.package.label();
            let mut fault = FaultMessage::new(&ContentFault::Unavailable {
                message,
                it_was: it_was.as_deref(),
                used_by: users.words.as_ref(),
                reference: self
                    .details
                    .contains(reference.as_str())
                    .then_some(reference.as_str()),
            });
            if relocated.is_some() {
                fault = fault.choice(
                    Choice::new(
                        MessageChoice::Choice("Use this folder"),
                        ContentPress::UseFolder(*i),
                    )
                    .locked_when(unsaved, wait()),
                );
            }
            if *unregistered && relocated.is_none() && known.is_some() {
                fault = fault.choice(
                    Choice::new(
                        MessageChoice::Choice("Register it again"),
                        ContentPress::Register(*i),
                    )
                    .locked_when(unsaved, wait()),
                );
            }
            // Round 25 family: a message action without an icon has the secondary border.
            // Ruling R21: the removal loses the package's place in the campaign, so it is a
            // `Lose` choice: the part puts it after every other choice, with `L` before it.
            fault = fault
                .choice(
                    Choice::new(
                        MessageChoice::Choice("Find the folder…"),
                        ContentPress::Find(*i),
                    )
                    .locked_when(
                        unsaved,
                        crate::sentence!("Save or discard changes before finding the folder."),
                    ),
                )
                .choice(
                    Choice::new(
                        MessageChoice::Lose("Remove from this campaign"),
                        ContentPress::Remove(*i),
                    )
                    .locked_when(self.selections_changed(), wait()),
                );
            fault = self.user_actions(fault, &users);
            // The package's identifier stays out of the words until the DM opens its details.
            fault = fault.choice(Choice::new(
                MessageChoice::Link {
                    word: "Technical details",
                    hover: None,
                },
                ContentPress::Details(*i),
            ));
            messages.outcome(fault);
        }
    }

    /// Do a package fault's choice from the footer: on the state this frame reads, by the
    /// package's id or the selection's place.
    fn package_press(&mut self, ctx: &StateContext, campaigns: &Campaigns, press: ContentPress) {
        if matches!(press, ContentPress::Remove(_)) && self.selections_changed() {
            self.fail(
                Cause::Failed,
                "Save or discard package selections first.".into(),
            );
            return;
        }
        let unavailable = self.package_warnings_of(campaigns).unavailable;
        let Some(snapshot) = self.snapshot.as_mut() else {
            return;
        };
        let catalogue = &snapshot.catalogue;
        let document = &mut snapshot.document;
        let mut remove = None;
        match press {
            ContentPress::OpenManifest(id) | ContentPress::WriteManifest(id) => {
                let Some(module) = campaigns.modules().iter().find(|module| module.id == id) else {
                    return;
                };
                let (Some(problem), Some(entry)) = (
                    catalogue.manifest_problems.get(&id),
                    catalogue.entries.get(&id),
                ) else {
                    return;
                };
                let path = entry.entry.path.clone();
                if press == ContentPress::OpenManifest(id) {
                    ctx.set(
                        crate::requests::OPEN_LIBRARY_REPAIR,
                        crate::requests::LibraryRepair::file(module.path.join(&path)),
                    );
                    return;
                }
                let exists = manifest_on_disk(module, &path, problem);
                match crate::content_workspace::ManifestWrite::write_as(module, &path, exists) {
                    Ok(write) => {
                        // The package's manifest is one file for every campaign: a write here
                        // ends another campaign's write of it, whose Undo would undo this one.
                        for campaign in campaigns.all() {
                            self.results.owner_changed(&PageOwner {
                                campaign: campaign.id,
                                kind: PageResult::ManifestWrite(module.id),
                            });
                        }
                        let warning = write.act().warning().map(str::to_owned);
                        new_result!(
                            self,
                            Payload::ManifestWrite {
                                package: module.id,
                                name: module.name.clone(),
                                write,
                            }
                        );
                        self.manifest_changed(warning);
                    }
                    Err(error) => self.answer = answer_in(&self.active, Cause::Failed, error),
                }
                return;
            }
            _ => {}
        }
        if let ContentPress::Details(at) = press {
            if let Some(reference) = unavailable
                .iter()
                .find(|unavailable| unavailable.index == at)
                .map(|unavailable| unavailable.selection.package.label())
                && !self.details.remove(&reference)
            {
                self.details.insert(reference);
            }
            return;
        }
        let at = match press {
            ContentPress::UseFolder(at)
            | ContentPress::Register(at)
            | ContentPress::Find(at)
            | ContentPress::Remove(at) => at,
            _ => return,
        };
        // A new act on a package: an earlier failure no longer answers the last act.
        self.answer = None;
        let Some(Unavailable {
            index: i,
            selection,
            registered,
            known,
            relocated,
            ..
        }) = unavailable
            .into_iter()
            .find(|unavailable| unavailable.index == at)
        else {
            return;
        };
        let found = match press {
            ContentPress::UseFolder(_) => relocated.map(|m| {
                find_package_folder(&selection.package, selection.name.as_deref(), &m.path)
            }),
            ContentPress::Register(_) => known.as_ref().map(|known| {
                find_package_folder(&selection.package, selection.name.as_deref(), &known.path)
            }),
            ContentPress::Find(_) => crate::hermetic::pick_folder_from(
                known.as_ref().and_then(|module| module.path.parent()),
            )
            .map(|folder| {
                find_package_folder(&selection.package, selection.name.as_deref(), &folder)
            }),
            _ => {
                remove = Some(i);
                None
            }
        };
        match found {
            Some(Ok(module)) => {
                self.package_change = Some(PackageChange::Recover {
                    module,
                    previous: registered,
                });
            }
            Some(Err(words)) => {
                self.answer = answer_in(
                    &self.active,
                    Cause::Refused {
                        package: selection.package.label(),
                    },
                    words,
                )
            }
            None => {}
        }
        if let Some(i) = remove {
            if snapshot.conflicting_choices.is_some() {
                self.fail(Cause::Failed, recovery::CHANGED.to_owned());
                return;
            }
            let name = selection.display_name().to_owned();
            let before = document.selections.clone();
            let users = self.uses.of(&before[i], catalogue);
            let mut choices = before.clone();
            choices.remove(i);
            match document.save(catalogue, choices) {
                Ok(()) => {
                    self.saved_selections = document.choices.base().clone();
                    self.removal_text_preparations += 1;
                    let (words, warning) = removal_words(&name, &users);
                    new_result!(
                        self,
                        Payload::Removed(RemovedPackage {
                            name,
                            words,
                            warning,
                            before,
                            after: document.selections.clone(),
                            users,
                        })
                    );
                    self.wrote_choices();
                }
                Err(error) => {
                    self.answer = answer_in(&self.active, Cause::Failed, error);
                }
            }
        }
    }
}

/// The catalogue's and the closure's errors that the issue list shows: not those that a
/// Campaign.md flag or a package's manifest fault already says.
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

/// Read what the Packages page shows: invalid notes to repair, and the campaign's packages.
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

/// `needed by Ember Cultist, Arena Final`: the one form of what keeps an entry selected, in the
/// package list's rows and in `Included automatically` (round 28 FB7).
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

/// A test's Apply that has not finished (`CampaignContent::hold_apply`).
#[cfg(any(test, feature = "test-support"))]
pub struct HeldApply(mpsc::Sender<Checked>);

#[cfg(any(test, feature = "test-support"))]
impl HeldApply {
    /// The worker ends without a result (an unwind), and wakes nothing.
    pub fn vanish(self) {}

    /// The Apply's result comes in: this report, nothing to review.
    pub fn finish_with(self, applied: Applied) {
        let _ = self.0.send(Checked::applied(Ok(applied)));
    }

    /// An Apply's Undo comes in: what it did, for this Apply, nothing to review.
    pub fn finish_undo(self, applied: Applied, undone: Undone) {
        let _ = self.0.send(Checked {
            change: FinishedAct::Undone(AppliedReport::of(applied), undone),
            proposals: Ok(Vec::new()),
        });
    }

    /// The Apply's result comes in: nothing changed, nothing to review.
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
