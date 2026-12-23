//! The package choices of the open campaign, and the review of its imported notes.
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, Closure, Dependencies, EntryRef, ModuleIndex,
        PackageSelection, Selection, WorkingChoices, repair_problem,
    },
    design::{self, ResultOrder, Save, count, reader::human_label},
    persistence::{Campaign, Module},
    requests::LibraryRepair,
    state_context::StateContext,
};
use list_formats::RetainedTasks;
use splat::character::campaign_package::{self, Applied, Move, Outcome, Proposal, Undone};
use splat::content::{Requirements, layout::FlagKind, list_formats, required_references};
use splat_content::matching::KeyedNames;
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};
use std::{fs, mem};
use uuid::Uuid;

const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
const CHOICES_CHANGED: &str = "Package selections changed. Review them here.";
pub const CHANGED_ON_DISK: &str = "Package selections changed on disk. Review your selections, then discard them to see the file.";
pub const APPLY_HINT: &str = "Moves update sheets and add D&D Beyond IDs to package notes. Archive unused notes in a separate review.";

type ChoiceBase = (Vec<PackageSelection>, RetainedTasks);

pub struct Snapshot {
    file: CampaignDocument,
    choices: WorkingChoices,
    /// The draft took other choices as a whole.
    replaced: bool,
    /// The choices that the draft began with, when the file has others now.
    conflict: Option<ChoiceBase>,
    /// Every pending package choice sees the actual text of its first successful save.
    next_save: Arc<OnceLock<RetainedTasks>>,
    /// Why the last Save of this draft failed.
    failed: Option<String>,
    stored: bool,
    catalogue: Arc<Catalogue>,
    closure: Closure,
    dependencies: Dependencies,
    counts: HashMap<Uuid, Counts>,
    moved: HashMap<Uuid, Module>,
    /// The notes of the campaign that Splat cannot read, and why.
    unreadable: Vec<(String, String)>,
    affected: Vec<(Uuid, String)>,
    /// Which notes need what is gone, for each choice in the file whose package is gone.
    needs: HashMap<usize, String>,
    subtitles: HashMap<Uuid, String>,
    names: HashMap<Option<Uuid>, KeyedNames<Uuid>>,
    listed: Option<Listed>,
    issues: Option<Arc<Issues>>,
}

/// The entries of one package and search.
type Listed = ((Option<Uuid>, String), Arc<Vec<Uuid>>);

#[derive(Default, Clone, Copy)]
struct Counts {
    total: usize,
    required: usize,
    ticked: usize,
}

pub struct PackageRow {
    pub id: Uuid,
    pub name: String,
    pub total: usize,
    pub required: usize,
    pub ticked: usize,
    pub chosen: bool,
    pub checked: bool,
}

impl PackageRow {
    pub fn mixed(&self) -> bool {
        !self.checked && self.ticked > 0
    }

    pub fn detail(&self) -> String {
        let entries = count(self.total, "entry", "entries");
        match (self.checked, self.ticked, self.total) {
            (true, _, 0) => "Future additions included".into(),
            (true, ..) => format!("All chosen · {entries}"),
            (false, _, 0) => "None chosen".into(),
            (false, 0, _) => format!("None chosen · {entries}"),
            (false, ticked, total) => {
                let mut words = format!("{} of {total} chosen", ticked - self.required);
                if self.required > 0 {
                    words += &format!(" · {} required", self.required);
                }
                words
            }
        }
    }
}

pub struct EntryRow {
    pub name: String,
    pub subtitle: String,
    pub path: String,
    pub needed: Option<String>,
    pub checked: bool,
}

pub struct Issue {
    pub words: String,
    pub choose_rules: bool,
    pub repairs: Vec<(String, LibraryRepair)>,
}

pub struct Issues {
    pub heading: String,
    /// More than entries that notes need and no package has.
    pub open: bool,
    pub rows: Vec<Issue>,
    pub affected: Vec<(Uuid, String)>,
}

pub struct Missing {
    pub index: usize,
    pub words: String,
    pub reference: String,
    pub suggested: Option<(&'static str, PathBuf)>,
    pub parent: Option<PathBuf>,
}

pub fn load_snapshot(
    campaign: &Campaign,
    modules: &[Module],
    unregistered: &[Module],
) -> Result<Snapshot, String> {
    let (file, catalogue) = Catalogue::load_with_document(modules, campaign)?;
    let mut snapshot = Snapshot::new(file, catalogue);
    for choice in &snapshot.file.selections {
        let known = modules.iter().chain(unregistered);
        let mut known = known.filter(|module| Some(module.id) == choice.package.id);
        if let Some(known) = known.next().filter(|module| !module.path.is_dir())
            && let Some(moved) = relocated_package(known, modules)
        {
            snapshot.moved.insert(known.id, moved);
        }
    }
    Ok(snapshot)
}

fn targets(entries: &[EntryRef]) -> Vec<String> {
    let mut targets: Vec<_> = entries
        .iter()
        .map(|entry| match &entry.link {
            Some(link) => list_formats::only_target(link).to_owned(),
            None => entry.label(),
        })
        .collect();
    targets.sort_unstable();
    targets
}

impl Snapshot {
    fn new(file: CampaignDocument, catalogue: Arc<Catalogue>) -> Self {
        let packages = catalogue.modules.iter().filter(|module| !module.private);
        let names = packages.map(|module| {
            let entries = module
                .entries
                .iter()
                .filter(|id| catalogue.selectable(**id));
            let named = entries.map(|id| (*id, catalogue.entries[id].entry.name.as_str()));
            (Some(module.id), KeyedNames::new(named))
        });
        let encounters = catalogue.entries.values();
        let encounters = encounters.filter(|item| item.private && item.entry.kind == "encounter");
        let affected = encounters.filter(|item| {
            matches!(required_references(&item.entry), Requirements::Known(references)
                if references.iter().any(|to| catalogue.resolve(to).is_err()))
        });
        let affected = affected.map(|item| (item.entry.id, item.entry.name.clone()));
        let folder = catalogue.campaign_files.iter();
        let unreadable = folder.flat_map(|folder| &folder.errors).map(|error| {
            let text = fs::read_to_string(file.campaign.path.join(&error.path));
            let why = text
                .ok()
                .and_then(|text| repair_problem(&error.path, &text).0);
            (
                error.path.clone(),
                why.unwrap_or_else(|| error.message.clone()),
            )
        });
        let mut snapshot = Self {
            choices: WorkingChoices::new(Vec::new(), &catalogue),
            replaced: false,
            conflict: None,
            next_save: Default::default(),
            failed: None,
            stored: false,
            closure: Closure::default(),
            dependencies: Dependencies::new(&catalogue),
            counts: HashMap::new(),
            moved: HashMap::new(),
            unreadable: unreadable.collect(),
            affected: affected.collect(),
            needs: HashMap::new(),
            subtitles: crate::library::catalogue_subtitles(&catalogue),
            names: names.collect(),
            listed: None,
            issues: None,
            catalogue,
            file,
        };
        snapshot.set(snapshot.file.selections.clone());
        snapshot
    }

    fn changed(&self) -> bool {
        self.replaced || self.choices.edited()
    }

    fn check_restore(
        &self,
        id: Option<Uuid>,
        name: String,
    ) -> impl Fn(&Self) -> Result<(), String> + use<> {
        let saved = self.next_save.clone();
        let before = RetainedTasks::read(&self.file.text).task(id, &name);
        move |snapshot| {
            let now = RetainedTasks::read(&snapshot.file.text).task(id, &name)?;
            let unchanged = before.as_ref().is_ok_and(|old| *old == now);
            let ours = || {
                saved
                    .get()
                    .is_some_and(|after| after.task(id, &name) == Ok(now))
            };
            if unchanged || before.is_ok() && ours() {
                Ok(())
            } else {
                Err(format!("The choice for “{name}” changed in Campaign.md."))
            }
        }
    }

    // A draft or Undo chooses entries. Their labels belong to the current file.
    fn keep_labels(&self, choices: &mut [PackageSelection]) {
        let mut tasks = list_formats::PackageChoices::read(&self.file.text);
        for choice in choices {
            if let (Some(Selection::Selected { entries: saved }), Selection::Selected { entries }) = (
                self.file.task_selection(&mut tasks, choice),
                &mut choice.selection,
            ) {
                if targets(&saved) == targets(entries) {
                    *entries = saved;
                    continue;
                }
                let mut labels = HashMap::new();
                for entry in saved.iter().rev() {
                    labels
                        .entry(entry.label())
                        .or_insert_with(Vec::new)
                        .push(&entry.link);
                }
                for entry in entries {
                    if let Some(link) = labels.get_mut(&entry.label()).and_then(Vec::pop) {
                        entry.link.clone_from(link);
                    }
                }
            }
        }
    }

    fn set(&mut self, mut choices: Vec<PackageSelection>) {
        self.keep_labels(&mut choices);
        let catalogue = &self.catalogue;
        let closure = catalogue.closure(&choices, self.file.campaign.id);
        self.replaced = choices != self.file.selections;
        self.conflict = self.conflict.take().filter(|_| self.replaced);
        self.choices = WorkingChoices::new(choices, catalogue);
        self.dependencies.reset(&closure, catalogue);
        let required = closure.required.keys();
        let names = required.map(|id| (*id, catalogue.entries[id].entry.name.as_str()));
        self.names.insert(None, KeyedNames::new(names));
        let packages = catalogue.modules.iter().filter(|module| !module.private);
        let counts = packages.map(|module| {
            let mut counts = Counts::default();
            for id in module
                .entries
                .iter()
                .filter(|id| catalogue.selectable(**id))
            {
                let required = closure.required.contains_key(id);
                counts.total += 1;
                counts.required += usize::from(required);
                counts.ticked += usize::from(required || closure.direct.contains(id));
            }
            (module.id, counts)
        });
        self.counts = counts.collect();
        let choices = self.file.selections.iter().enumerate();
        let gone = choices.filter(|(_, choice)| self.package(&choice.package).is_none());
        let needs = gone.filter_map(|(index, choice)| {
            let words = closure.needs_missing(&self.catalogue, &choice.selection)?;
            Some((index, words))
        });
        self.needs = needs.collect();
        self.closure = closure;
        (self.listed, self.issues, self.failed, self.stored) = (None, None, None, false);
    }

    fn choice_base(&self) -> ChoiceBase {
        self.conflict.clone().unwrap_or_else(|| {
            (
                self.file.selections.clone(),
                RetainedTasks::read(&self.file.text),
            )
        })
    }

    /// Put a draft on this file. `before` has the choices that the draft began with.
    fn restore(&mut self, before: ChoiceBase, choices: Vec<PackageSelection>) {
        let file = &self.file.selections;
        let now = RetainedTasks::read(&self.file.text);
        let changed = before.0 != *file
            || before.1.changed(&now)
            || before.0.iter().zip(file).any(|(old, current)| {
                let id = current.package.id;
                let name = current.display_name();
                let Some(draft) = choices.iter().find(|c| c.package == current.package) else {
                    // Clear leaves the line in the file.
                    return false;
                };
                if !before.1.changed_task(&now, id, name) {
                    return false;
                }
                let (Selection::Selected { entries: was }, Selection::Selected { entries: saved }) =
                    (&old.selection, &current.selection)
                else {
                    return false;
                };
                let Selection::Selected { entries } = &draft.selection else {
                    return true;
                };
                let kept: BTreeSet<_> = entries.iter().map(EntryRef::label).collect();
                was.iter()
                    .zip(saved)
                    .any(|(a, b)| a.link != b.link && !kept.contains(&b.label()))
            });
        self.conflict = (changed && choices != *file).then_some(before);
        self.set(choices);
    }

    fn save(&mut self, mut choices: Vec<PackageSelection>) -> Result<(), String> {
        self.keep_labels(&mut choices);
        let before = mem::replace(&mut self.file.selections, choices);
        if let Err(error) = self.file.save() {
            self.file.selections = before;
            return Err(error);
        }
        let save = mem::take(&mut self.next_save);
        save.get_or_init(|| RetainedTasks::read(&self.file.text));
        self.set(self.file.selections.clone());
        Ok(())
    }

    fn tick(&mut self, package: Uuid, id: Uuid, checked: bool) {
        let name = self.catalogue.package_name(package);
        self.choices.tick(package, &name, id, checked);
        (self.issues, self.failed, self.stored) = (None, None, false);
        let changes = self
            .dependencies
            .tick(&self.catalogue, &mut self.closure, id, checked);
        for (id, was_direct, was_required) in changes {
            let entry = &self.catalogue.entries[&id];
            let required = self.closure.required.contains_key(&id);
            if required != was_required {
                let names = self.names.entry(None).or_default();
                if required {
                    names.put(id, &entry.entry.name);
                } else {
                    names.remove(&id);
                }
                self.listed = (self.listed.take()).filter(|((package, _), _)| package.is_some());
            }
            if self.catalogue.selectable(id)
                && let Some(counts) = self.counts.get_mut(&entry.owner)
            {
                let ticked = required || self.closure.direct.contains(&id);
                let count =
                    |now: usize, is: bool, was: bool| now + usize::from(is) - usize::from(was);
                counts.required = count(counts.required, required, was_required);
                counts.ticked = count(counts.ticked, ticked, was_required || was_direct);
            }
        }
    }

    fn package(&self, reference: &EntryRef) -> Option<&ModuleIndex> {
        let id = self.catalogue.resolve_ref(reference).ok()?;
        self.catalogue.modules.iter().find(|module| module.id == id)
    }

    fn missing_name(&self, campaigns: &Campaigns, choice: &PackageSelection) -> String {
        let id = choice.package.id;
        let registered = id.filter(|id| campaigns.registered_module(*id).is_some());
        registered.map_or_else(
            || choice.display_name().to_owned(),
            |id| self.catalogue.package_label(id),
        )
    }

    /// Each note by its name. Notes with one name also say their package and file.
    fn labels<'a>(&self, ids: impl IntoIterator<Item = &'a Uuid>) -> Vec<(Uuid, String)> {
        let items = &self.catalogue.entries;
        let found: Vec<_> = ids.into_iter().filter_map(|id| items.get(id)).collect();
        let mut named = HashMap::<&str, usize>::new();
        for item in &found {
            *named.entry(&item.entry.name).or_default() += 1;
        }
        let labels = found.iter().map(|item| {
            let (entry, owner) = (&item.entry, self.owner(item.private, item.owner));
            let label = match named[entry.name.as_str()] {
                1 => entry.name.clone(),
                _ => format!("{owner} · {} · {}", entry.name, entry.path),
            };
            (entry.id, label)
        });
        let mut labels: Vec<_> = labels.collect();
        labels.sort_by(|a, b| a.1.cmp(&b.1));
        labels
    }

    fn owner(&self, private: bool, package: Uuid) -> String {
        match private {
            true => "Campaign".to_owned(),
            false => self.catalogue.package_label(package),
        }
    }

    fn find_issues(&self, modules: &[Module]) -> Issues {
        let catalogue = &self.catalogue;
        let campaign = &self.file.campaign;
        let mut rows = Vec::new();
        let mut row = |words, choose_rules, repairs| {
            rows.push(Issue {
                words,
                choose_rules,
                repairs,
            });
        };
        let own = catalogue.entries.get(&campaign.id);
        let flags = own.map_or(&[][..], |item| &item.entry.flags);
        for flag in flags {
            let words = flag.message.replacen("Line ", "line ", 1);
            let rules = flag.kind == FlagKind::RuleChoice;
            row(format!("Campaign.md, {words}"), rules, Vec::new());
        }
        for (path, why) in &self.unreadable {
            let file = campaign.path.join(path);
            let label = format!("Repair {} in Library", file_name(&file));
            let words = format!("{path} cannot be read. {why}");
            row(words, false, vec![(label, LibraryRepair::file(file))]);
        }
        for (id, repair) in &catalogue.manifest_problems {
            let Some(module) = modules.iter().find(|module| module.id == *id) else {
                continue;
            };
            let label = catalogue.package_label(*id);
            let words = format!("{label}: {}", repair.problem);
            let file = LibraryRepair::file(module.path.join(&repair.path));
            let open = (format!("Open {label} in Library"), file);
            row(words, false, vec![open]);
        }
        let missing = &self.closure.missing_dependencies;
        let missing_words: BTreeSet<_> = missing.iter().map(|issue| &issue.message).collect();
        let said = |error: &str| {
            missing_words.contains(&error.to_owned())
                || error.starts_with("Selected package unavailable: ")
                || flags.iter().any(|flag| {
                    let words = flag.words();
                    error.contains(words.as_deref().unwrap_or(&flag.message))
                })
                || (self.unreadable.iter()).any(|(path, _)| error.starts_with(&format!("{path}: ")))
                || catalogue.manifest_problems.iter().any(|(id, repair)| {
                    error.contains(&repair.problem)
                        || error.contains(&catalogue.entries[id].entry.path)
                })
        };
        let errors = catalogue.errors.iter().chain(&self.closure.errors);
        for error in errors.filter(|error| !said(error)) {
            row(error.clone(), false, Vec::new());
        }
        for issue in missing {
            let repairs = self
                .labels(&issue.owners)
                .into_iter()
                .filter_map(|(id, name)| {
                    let path = catalogue.file_path_of(id)?.to_path_buf();
                    let target = issue.target.as_ref();
                    let line = target.and_then(|target| {
                        list_formats::row_linking(&catalogue.entries[&id].entry, target)
                    });
                    let place =
                        line.map_or_else(|| issue.reference.clone(), |at| format!("line {at}"));
                    let link = target.map(|target| (target.clone(), issue.message.clone()));
                    let label = format!("Repair {name} in Library · {place}");
                    Some((label, LibraryRepair { path, link }))
                });
            row(issue.message.clone(), false, repairs.collect());
        }
        let mut heading = crate::content_actions::content_issue_count(rows.len());
        if !self.affected.is_empty() {
            let affected = count(
                self.affected.len(),
                "affected encounter",
                "affected encounters",
            );
            heading += &format!(" · {affected}");
        }
        Issues {
            heading,
            open: !flags.is_empty()
                || !self.unreadable.is_empty()
                || !catalogue.manifest_problems.is_empty(),
            rows,
            affected: self.affected.clone(),
        }
    }
}

/// The checks of the campaign’s imported notes.
#[derive(Default)]
pub struct Review {
    campaign: Option<Uuid>,
    checked_at: Option<Instant>,
    pending: Option<Check>,
    /// The changes that can be made come first.
    pub rows: Vec<Proposal>,
    pub failure: Option<String>,
    /// The names that more than one change has.
    repeated: BTreeSet<String>,
    declined: BTreeSet<String>,
    stored: BTreeSet<String>,
}

struct Check {
    receiver: mpsc::Receiver<Checked>,
    writing: Option<ResultOrder>,
}

type Checked = (Option<Change>, Result<Vec<Proposal>, String>);

enum Change {
    Applied(Applied),
    Undone(Undone),
}

enum Act {
    Apply(Vec<Proposal>),
    Undo(ResultOrder, Applied),
}

impl Review {
    pub fn checking(&self) -> bool {
        self.pending.is_some()
    }

    pub fn available(&self) -> usize {
        self.rows.partition_point(|change| change.blocked.is_none())
    }

    pub fn chosen(&self, change: &Proposal) -> bool {
        change.blocked.is_none() && !self.declined.contains(&change.key)
    }

    pub fn choose(&mut self, key: &str, chosen: bool) {
        match chosen {
            true => drop(self.declined.remove(key)),
            false => drop(self.declined.insert(key.to_owned())),
        }
    }

    pub fn choose_all(&mut self, chosen: bool) {
        let keys = self.rows.iter().map(|change| change.key.clone());
        for key in keys.collect::<Vec<_>>() {
            self.choose(&key, chosen);
        }
    }

    /// What the change does, and its file when another change has the same name.
    pub fn words<'a>(&self, change: &'a Proposal) -> (String, Option<&'a str>) {
        let act = match &change.change {
            Move::ToPackage(package) => format!("move to {package}"),
            Move::ToCampaign => {
                "move back to the campaign package; its package is no longer chosen".to_owned()
            }
            Move::Forget => "remove; no current entry uses it".to_owned(),
            Move::Unknown => "cannot be checked".to_owned(),
            Move::UpdateSheet => "update links to the chosen definitions".to_owned(),
        };
        let kind = splat::content::dm_words::kind_word(&change.kind).to_lowercase();
        let words = format!("{} ({kind}): {act}", change.name);
        let file = change.review_file.as_ref().map(|(_, path)| path.as_str());
        let file = change.removal_path().or(file);
        (words, file.filter(|_| self.repeated.contains(&change.name)))
    }
}

#[derive(Default)]
pub struct CampaignContent {
    pub acts: design::Acts<Self>,
    pub review: Review,
    pub module: Option<Uuid>,
    pub search: String,
    pub choices_written: bool,
    active: Option<Campaign>,
    pending: Option<mpsc::Receiver<Result<Snapshot, String>>>,
    snapshot: Option<Snapshot>,
    error: Option<String>,
    refresh_pending: bool,
    undo_apply: Option<(ResultOrder, Applied)>,
    editor: Editor,
}

/// The file and its draft.
impl CampaignContent {
    /// Read what waits, and answer the open campaign.
    pub fn prepare(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        drafts: Option<&mut Drafts>,
    ) -> Option<Campaign> {
        let active = campaigns.active_campaign()?;
        let same = self.active.as_ref();
        if same.is_none_or(|open| open.id != active.id || open.path != active.path) {
            (self.snapshot, self.module) = (None, None);
            self.search.clear();
            self.reload(ctx, campaigns);
        } else if self.refresh_pending {
            self.reload(ctx, campaigns);
        }
        if self.take_load(campaigns)
            && let Some(drafts) = drafts
        {
            self.recover(drafts);
        }
        Some(active)
    }

    /// Read the files again. A draft stays.
    pub fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        let Some(campaign) = campaigns.active_campaign() else {
            return;
        };
        self.active = Some(campaign.clone());
        self.refresh_pending = false;
        self.review.checked_at = None;
        self.error = None;
        let modules = campaigns.modules().to_vec();
        let unregistered = campaigns.unregistered_modules().to_vec();
        let load = move || load_snapshot(&campaign, &modules, &unregistered);
        self.pending = Some(ctx.background(load));
    }

    fn take_load(&mut self, campaigns: &Campaigns) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        let loaded = match pending.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            loaded => loaded.unwrap_or_else(|_| Err("Loading stopped. Try again.".into())),
        };
        self.pending = None;
        let old = self.snapshot.take().filter(Snapshot::changed);
        match loaded {
            Err(error) => (self.error, self.snapshot) = (Some(error), old),
            Ok(mut new) => {
                campaigns.remember_campaign_document(&new.file);
                if let Some(old) = old {
                    let choices = old.choices.ordered();
                    new.restore(old.choice_base(), choices);
                    new.next_save = old.next_save;
                }
                self.module = self.module.filter(|id| new.counts.contains_key(id));
                self.snapshot = Some(new);
            }
        }
        true
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn refresh_destination(&mut self, _root: &Path) {
        self.refresh_pending = self.active.is_some();
    }

    pub fn apply_package_change(&mut self, campaigns: &mut Campaigns) -> Option<PathBuf> {
        let path = campaigns.package_refresh.take()?;
        self.refresh_pending = true;
        Some(path)
    }

    pub fn dirty(&self) -> bool {
        self.snapshot.as_ref().is_some_and(Snapshot::changed)
    }

    pub fn selection_draft(&self) -> Option<Uuid> {
        let active = self.active.as_ref().filter(|_| self.dirty());
        active.map(|campaign| campaign.id)
    }

    fn current(&mut self) -> Result<&mut Snapshot, String> {
        let wait = || "Wait for the campaign to load.".to_owned();
        self.snapshot.as_mut().ok_or_else(wait)
    }

    pub fn save_state(&self) -> Option<Save<'static>> {
        let snapshot = self.snapshot.as_ref()?;
        let waits = match snapshot.conflict {
            _ if self.loading() => Some("Wait for the campaign to load."),
            Some(_) => Some(CHANGED_ON_DISK),
            None => None,
        };
        Some(Save {
            changed: snapshot.changed(),
            waits: waits.map(Into::into),
            failed: snapshot.failed.is_some(),
            ..Save::default()
        })
    }

    pub fn save_error(&self) -> Option<&str> {
        self.snapshot.as_ref()?.failed.as_deref()
    }

    pub fn save_now(&mut self) {
        if !self.save_state().is_some_and(|save| save.can_save()) {
            return;
        }
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let mut choices = snapshot.choices.ordered();
        for choice in &mut choices {
            if let Some(package) = snapshot.package(&choice.package) {
                choice.name = Some(package.name.clone());
            }
        }
        match snapshot.save(choices) {
            Ok(()) => self.wrote_choices(),
            Err(why) => snapshot.failed = Some(why),
        }
    }

    fn wrote_choices(&mut self) {
        self.review.checked_at = None;
        self.choices_written = true;
    }

    pub fn discard_choices(&mut self) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let choices = snapshot.choices.ordered();
        let saved = snapshot.file.selections.clone();
        let before = snapshot.choice_base();
        snapshot.set(saved);
        for package in &snapshot.catalogue.modules {
            self.acts.changed(package.id);
        }
        self.acts.done(
            "discard",
            "Discarded the Package selections draft.",
            "Undo discard of Package selections",
            move |page| {
                let snapshot = page.current()?;
                if snapshot.changed() {
                    return Err(CHOICES_CHANGED.into());
                }
                snapshot.restore(before.clone(), choices.clone());
                Ok(())
            },
        );
    }

    pub fn recover(&mut self, drafts: &mut Drafts) {
        /// The choices that the draft began with, and its choices. The third value keeps the exact task lines.
        type Choices = (Vec<PackageSelection>, Vec<PackageSelection>, RetainedTasks);
        let Some(id) = drafts.campaign() else { return };
        let review = &mut self.review;
        if review.campaign.is_none_or(|owner| owner == id) {
            let (claim, work) = drafts.claim(&self.editor, Kind::PACKAGE_REVIEW);
            if let Some(declined) = work {
                (review.campaign, review.declined) = (Some(id), declined);
            }
            if claim.is_open(drafts) && review.stored == review.declined {
                claim.unchanged(drafts);
            } else if claim.can_write(drafts) {
                claim.changes(drafts, !review.declined.is_empty(), || &review.declined);
                review.stored.clone_from(&review.declined);
            }
        }
        let here = self.active.as_ref().is_some_and(|open| open.id == id);
        let Some(snapshot) = self.snapshot.as_mut().filter(|_| here) else {
            return;
        };
        let (claim, work) = drafts.claim::<Choices>(&self.editor, Kind::PACKAGE_CHOICES);
        if let Some((before, choices, retained)) = work {
            snapshot.restore((before, retained), choices);
        }
        if !claim.can_write(drafts) {
            return;
        }
        if snapshot.stored && claim.is_open(drafts) {
            claim.unchanged(drafts);
        } else if snapshot.changed() {
            let (before, retained) = snapshot.choice_base();
            let choices = snapshot.choices.clone();
            claim.defer(drafts, move || (before, choices.ordered(), retained));
        } else {
            claim.resolved(drafts);
        }
        snapshot.stored = true;
    }
}

/// Which packages and entries the campaign uses.
impl CampaignContent {
    /// How many entries the campaign has, for the page's header.
    pub fn context(&self) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        let ticked = snapshot.counts.values().map(|counts| counts.ticked).sum();
        let entries = match ticked {
            0 => "0 package entries".into(),
            _ => count(ticked, "package entry", "package entries"),
        };
        let when = match snapshot.changed() {
            true => "after saving",
            false => "available",
        };
        Some(format!("{entries} {when}"))
    }

    pub fn package_rows(&self) -> Vec<PackageRow> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let packages = snapshot.catalogue.modules.iter();
        let rows = packages.filter(|package| !package.private).map(|package| {
            let chosen = snapshot.choices.chosen(package.id);
            let Counts {
                total,
                required,
                ticked,
            } = snapshot.counts[&package.id];
            PackageRow {
                id: package.id,
                name: snapshot.catalogue.package_label(package.id),
                total,
                required,
                ticked,
                chosen: snapshot.choices.enabled(package.id),
                checked: chosen.is_some_and(|choice| choice.selection == Selection::All),
            }
        });
        rows.collect()
    }

    pub fn toggle_package(&mut self, package: Uuid, on: bool) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let name = snapshot.catalogue.package_label(package);
        let (words, verb) = match on {
            true => (format!("Using “{name}”."), "use"),
            false => (format!("Cleared “{name}”."), "clear"),
        };
        let selection = on.then_some(Selection::All);
        self.choice(package, selection, words, format!("Undo {verb} {name}"));
    }

    fn choice(&mut self, id: Uuid, new: Option<Selection>, words: String, undo: String) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let is_it = move |snapshot: &Snapshot, choice: &PackageSelection| {
            snapshot.package(&choice.package).map(|package| package.id) == Some(id)
        };
        let mut choices = snapshot.choices.ordered();
        let found = choices.iter().position(|choice| is_it(snapshot, choice));
        let at = found.unwrap_or(choices.len());
        let before = found.map(|at| choices.remove(at));
        if before.as_ref().map(|choice| &choice.selection) == new.as_ref() {
            return;
        }
        if let Some(selection) = new.clone() {
            let name = snapshot.catalogue.package_name(id);
            let whole = || PackageSelection::all(Some(name), id);
            let mut choice = before.clone().unwrap_or_else(whole);
            choice.selection = selection;
            choices.insert(at, choice);
        }
        let name = before
            .as_ref()
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| snapshot.catalogue.package_name(id));
        let check = snapshot.check_restore(Some(id), name);
        // A second Clear can make the draft look clean. Its Undo still belongs
        // to the file the restored choices were made against.
        let conflict = snapshot.conflict.clone();
        snapshot.set(choices);
        self.acts.changed("discard");
        self.acts.done(id, words, undo, move |page| {
            let snapshot = page.current()?;
            check(snapshot)?;
            let chosen = snapshot.choices.chosen(id);
            if chosen.map(|choice| &choice.selection) != new.as_ref() {
                return Err(CHOICES_CHANGED.into());
            }
            let mut choices = snapshot.choices.ordered();
            choices.retain(|choice| !is_it(snapshot, choice));
            if let Some(old) = &before {
                choices.insert(at.min(choices.len()), old.clone());
            }
            let base = conflict.clone().unwrap_or_else(|| snapshot.choice_base());
            snapshot.restore(base, choices);
            Ok(())
        });
    }

    pub fn toggle_entry(&mut self, package: Uuid, id: Uuid, checked: bool) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let closure = &snapshot.closure;
        if closure.required.contains_key(&id) || closure.direct.contains(&id) == checked {
            return;
        }
        let whole = snapshot.choices.chosen(package);
        if whole.is_none_or(|choice| choice.selection != Selection::All) {
            self.acts.changed(package);
            self.acts.changed("discard");
            return snapshot.tick(package, id, checked);
        }
        let catalogue = &snapshot.catalogue;
        let modules = catalogue
            .modules
            .iter()
            .filter(|module| module.id == package);
        let entries = modules.flat_map(|module| &module.entries);
        let others = entries.filter(|other| **other != id && catalogue.selectable(**other));
        let entries: Vec<_> = others.map(|other| EntryRef::id(*other)).collect();
        let selection = (!entries.is_empty()).then_some(Selection::Selected { entries });
        let name = catalogue.package_label(package);
        let words =
            format!("{name} now uses individual choices. Future additions are not included.");
        self.choice(package, selection, words, format!("Undo change to {name}"));
    }

    pub fn needed_count(&self) -> usize {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or(0, |snapshot| snapshot.closure.required.len())
    }

    /// The entries of the open package that match the search, or the needed entries.
    pub fn entry_ids(&mut self) -> Arc<Vec<Uuid>> {
        let key = (self.module, self.search.to_lowercase());
        let Some(snapshot) = &mut self.snapshot else {
            return Arc::default();
        };
        if let Some((last, found)) = &snapshot.listed
            && *last == key
        {
            return found.clone();
        }
        let entries = &snapshot.catalogue.entries;
        let names = snapshot.names.get(&key.0);
        let found = names.map(|names| names.holding(&key.1).copied().collect());
        let mut ids: Vec<Uuid> = found.unwrap_or_default();
        ids.sort_by_cached_key(|id| (entries[id].entry.name.to_lowercase(), *id));
        let found = Arc::new(ids);
        snapshot.listed = Some((key, found.clone()));
        found
    }

    pub fn needed_users(&self, id: Uuid) -> Vec<(Uuid, String)> {
        let users = |snapshot: &Snapshot| Some(snapshot.labels(snapshot.closure.users.get(&id)?));
        self.snapshot.as_ref().and_then(users).unwrap_or_default()
    }

    pub fn entry_row(&self, id: Uuid) -> Option<EntryRow> {
        const NAMES: usize = 8;
        let snapshot = self.snapshot.as_ref()?;
        let item = snapshot.catalogue.entries.get(&id)?;
        let required = snapshot.closure.required.get(&id);
        let needed = required.map(|users| {
            let names: Vec<_> = users.iter().take(NAMES).map(String::as_str).collect();
            let more = match users.len().saturating_sub(NAMES) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!("needed by {}{more}", names.join(", "))
        });
        let subtitle = match self.module {
            Some(_) => snapshot.subtitles.get(&id).cloned().unwrap_or_default(),
            None => {
                let owner = snapshot.owner(item.private, item.owner);
                format!("{} · {owner}", human_label(&item.entry.kind))
            }
        };
        Some(EntryRow {
            name: item.entry.name.clone(),
            subtitle,
            path: item.entry.path.clone(),
            needed,
            checked: required.is_some() || snapshot.closure.direct.contains(&id),
        })
    }

    pub fn issues(&mut self, campaigns: &Campaigns) -> Option<Arc<Issues>> {
        let snapshot = self.snapshot.as_mut()?;
        if snapshot.issues.is_none() {
            snapshot.issues = Some(Arc::new(snapshot.find_issues(campaigns.modules())));
        }
        let issues = snapshot.issues.clone();
        issues.filter(|issues| !issues.rows.is_empty())
    }
}

/// Files and folders that are gone.
impl CampaignContent {
    pub fn create_folder(&mut self, ctx: &StateContext, campaigns: &Campaigns, folder: &Path) {
        match fs::create_dir_all(folder) {
            Ok(()) => self.reload(ctx, campaigns),
            Err(error) => {
                let why = splat_content::file_fault::on_make_folder(folder)(error);
                self.acts.refuse(why);
            }
        }
    }

    pub fn write_campaign_now(&mut self, campaigns: &mut Campaigns, active: &Campaign) {
        let write = match campaigns.write_campaign_again(active) {
            Ok(write) => write,
            Err(why) => return self.acts.refuse(why),
        };
        let restored = campaigns.active_campaign();
        campaigns.packages.done(
            active.id,
            "Campaign.md was written again.",
            format!("Undo write {}", write.path),
            move |campaigns| {
                let campaign = restored.as_ref().ok_or("Open a campaign first.")?;
                campaigns.undo_campaign_write(campaign, &write)?;
                campaigns.package_refresh = Some(campaign.path.clone());
                Ok(())
            },
        );
        self.refresh_pending = true;
    }

    /// The chosen packages that Splat cannot find.
    pub fn missing(&self, campaigns: &Campaigns) -> Vec<Missing> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let choices = snapshot.file.selections.iter().enumerate();
        let missing = choices.filter(|(_, choice)| snapshot.package(&choice.package).is_none());
        let missing = missing.map(|(index, choice)| {
            let name = snapshot.missing_name(campaigns, choice);
            let id = choice.package.id.unwrap_or_default();
            let registered = campaigns.registered_module(id);
            let known = registered.or_else(|| campaigns.unregistered_module(id));
            let from = known.map(|known| folder_words(&known.path));
            let gone = known.is_some() && registered.is_none();
            let (mut words, suggested) = match (snapshot.moved.get(&id), from) {
                (Some(moved), Some(from)) => (
                    format!(
                        "{name} moved from {from}/ to {}/.",
                        folder_words(&moved.path)
                    ),
                    Some(("Use this folder", moved.path.clone())),
                ),
                (_, Some(from)) if gone => (
                    format!("{name} is not registered. It was in {from}/."),
                    known.map(|known| ("Register it again", known.path.clone())),
                ),
                (_, Some(from)) => (
                    format!("Splat cannot find {name}. It was in {from}/."),
                    None,
                ),
                (_, None) => (format!("Splat cannot find {name}."), None),
            };
            if let Some(needs) = snapshot.needs.get(&index) {
                words += &format!(" {needs}");
            }
            Missing {
                index,
                words,
                reference: choice.package.label(),
                suggested,
                parent: known.and_then(|known| known.path.parent().map(Into::into)),
            }
        });
        missing.collect()
    }

    pub fn find(&mut self, campaigns: &mut Campaigns, index: usize, folder: &Path) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(choice) = snapshot.file.selections.get(index) else {
            return;
        };
        let name = snapshot.missing_name(campaigns, choice);
        if let Err(why) = use_folder(campaigns, &choice.package, &name, folder) {
            self.acts.refuse(why);
        }
    }

    pub fn remove(&mut self, campaigns: &Campaigns, index: usize) {
        let clean = |snapshot: &&mut Snapshot| !snapshot.changed();
        let Some(snapshot) = self.snapshot.as_mut().filter(clean) else {
            return;
        };
        let before = snapshot.file.selections.clone();
        let mut after = before.clone();
        if index >= after.len() {
            return;
        }
        let name = snapshot.missing_name(campaigns, &after.remove(index));
        let check = snapshot.check_restore(
            before[index].package.id,
            before[index].display_name().to_owned(),
        );
        if let Err(why) = snapshot.save(after) {
            return self.acts.refuse(why);
        }
        let after = snapshot.file.selections.clone();
        self.acts.done(
            "removed",
            format!("Removed “{name}” from this campaign."),
            format!("Undo remove {name}"),
            move |page| {
                let snapshot = page.current()?;
                if snapshot.changed() || snapshot.file.selections != after {
                    return Err(CHOICES_CHANGED.into());
                }
                check(snapshot)?;
                snapshot.save(before.clone())?;
                page.wrote_choices();
                Ok(())
            },
        );
        self.wrote_choices();
    }
}

/// The review of the imported notes.
impl CampaignContent {
    /// Answers whether an Apply finished and left nothing to say.
    pub fn tick(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> bool {
        let active = campaigns.active_campaign();
        let id = active.as_ref().map(|campaign| campaign.id);
        self.acts.campaign(id);
        if self.review.campaign != id && !self.applying() {
            self.review = Review {
                campaign: id,
                ..Review::default()
            };
        }
        let Some(active) = active else { return false };
        if let Some((id, applied)) = self.undo_apply.take() {
            self.start_check(ctx, campaigns, active, Some(Act::Undo(id, applied)));
            return false;
        }
        let clean = self.finish_check();
        let last = self.review.checked_at;
        if !cfg!(any(test, feature = "test-support"))
            && !self.review.checking()
            && last.is_none_or(|at| at.elapsed() >= CHECK_EVERY)
        {
            self.start_check(ctx, campaigns, active, None);
        }
        clean
    }

    pub fn applying(&self) -> bool {
        let writing = self
            .review
            .pending
            .as_ref()
            .is_some_and(|check| check.writing.is_some());
        self.undo_apply.is_some() || writing
    }

    pub fn apply_blocked(&self) -> Option<&'static str> {
        let review = &self.review;
        if review.checking() {
            Some("Checking the campaign package…")
        } else if self.dirty() {
            Some("Save or discard your selection changes first.")
        } else if !review.rows.iter().any(|change| review.chosen(change)) {
            Some("Tick a change to apply it.")
        } else {
            None
        }
    }

    pub fn apply_changes(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        if let Some(active) = campaigns.active_campaign()
            && self.apply_blocked().is_none()
        {
            let rows = self.review.rows.iter();
            let chosen = rows.filter(|change| self.review.chosen(change)).cloned();
            let act = Act::Apply(chosen.collect());
            self.start_check(ctx, campaigns, active, Some(act));
        }
    }

    fn start_check(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        campaign: Campaign,
        act: Option<Act>,
    ) {
        let modules = campaigns.modules().to_vec();
        let writing = act.as_ref().map(|act| match act {
            Act::Apply(_) => ResultOrder::step(),
            Act::Undo(id, _) => *id,
        });
        let receiver = ctx.background(move || {
            let destinations = || crate::content_workspace::destinations(&campaign.path, &modules);
            let records = match &campaign.dndbeyond_campaign_id {
                None => Ok(Vec::new()),
                Some(remote) => crate::hermetic::character_cache()
                    .and_then(|cache| cache.load_all(campaign.id, remote)),
            };
            let done = match (act, &records) {
                (Some(Act::Undo(_, applied)), _) => Some(Change::Undone(applied.undo())),
                (Some(Act::Apply(chosen)), Ok(records)) => {
                    let to = destinations();
                    let applied = campaign_package::apply(&campaign.path, &to, records, &chosen);
                    Some(Change::Applied(applied))
                }
                _ => None,
            };
            let check = |records: Vec<_>| {
                campaign_package::check(&campaign.path, &destinations(), &records)
            };
            (done, records.and_then(check))
        });
        self.review.pending = Some(Check { receiver, writing });
    }

    fn finish_check(&mut self) -> bool {
        let Some(check) = &self.review.pending else {
            return false;
        };
        let (done, rows) = match check.receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            checked => checked.unwrap_or_else(|_| {
                let stopped = "The campaign package check stopped.";
                (None, Err(stopped.to_owned()))
            }),
        };
        let ticket = check.writing;
        let review = &mut self.review;
        (review.pending, review.checked_at) = (None, Some(Instant::now()));
        (review.rows, review.failure) = match rows {
            Ok(rows) => {
                let keys: BTreeSet<_> = rows.iter().map(|change| &change.key).collect();
                review.declined.retain(|key| keys.contains(key));
                let mut names = BTreeSet::new();
                let again = rows.iter().filter(|change| !names.insert(&change.name));
                review.repeated = again.map(|change| change.name.clone()).collect();
                (rows, None)
            }
            Err(why) => (Vec::new(), Some(why)),
        };
        review.rows.sort_by_key(|change| change.blocked.is_some());
        let clean = match (ticket, done) {
            (Some(id), Some(Change::Applied(applied))) => self.show_applied(id, applied),
            (Some(id), Some(Change::Undone(undone))) => self.show_undone(id, undone),
            (Some(id), None) => {
                self.acts.answered(id, review.failure.clone());
                false
            }
            _ => false,
        };
        clean && self.review.failure.is_none()
    }

    fn show_applied(&mut self, id: ResultOrder, applied: Applied) -> bool {
        self.refresh_pending = true;
        let done = applied.done();
        let mut words = match done {
            0 if applied.wrote() => "Apply did not finish.".to_owned(),
            0 => "Nothing was applied.".to_owned(),
            _ => format!("{} applied.", count(done, "change", "changes")),
        };
        let mut stale = 0;
        for line in applied.lines() {
            match &line.outcome {
                Outcome::Stale => stale += 1,
                Outcome::NotDone {
                    reason,
                    added,
                    archived,
                } => {
                    let name = &line.proposal.name;
                    words += &format!(" Splat could not finish the change to {name}. {reason}");
                    if let Some(path) = added {
                        let file = file_name(path);
                        words += &format!(" Splat added the D&D Beyond data to {file}.");
                    }
                    if let Some(path) = archived {
                        words += &format!(" Its note is archived at {}.", file_name(path));
                    }
                }
                Outcome::Moved | Outcome::Removed { .. } => {}
            }
        }
        if stale > 0 {
            let changes = count(stale, "change", "changes");
            words += &format!(" Splat skipped {changes} because the review is out of date.");
        }
        let clean = done == applied.lines().len() && applied.not_known().is_none();
        if applied.undoable() {
            self.acts
                .done_at(id, "apply", words, "Undo apply", move |page| {
                    if page.review.checking() {
                        return Err("Wait for the check to finish.".into());
                    }
                    page.acts.wait(id);
                    page.undo_apply = Some((id, applied.clone()));
                    Ok(())
                });
        } else if applied.wrote() {
            words += " It has no Undo: a file changed at the same time.";
            self.acts.say("apply", words);
        } else {
            self.acts.refuse(words);
        }
        clean
    }

    fn show_undone(&mut self, id: ResultOrder, undone: Undone) -> bool {
        let why = match undone {
            Undone::Done { kept, faults } => {
                self.refresh_pending = true;
                let kept = kept.iter().map(|path| {
                    let file = file_name(path);
                    format!("Splat kept {file}: it changed since the Apply.")
                });
                let left: Vec<_> = kept.chain(faults).collect();
                let words = format!("Apply undone. {}", left.join(" "));
                self.acts.answered(id, None);
                self.acts.say("apply", words.trim_end());
                return left.is_empty();
            }
            Undone::Changed { path, refusal } => refusal.words(&path),
            Undone::NotKnown { path, .. } => {
                format!("{} changed during the Apply.", file_name(&path))
            }
            Undone::Needed { note, user } => format!(
                "{user} needs {}, which the Undo would remove.",
                file_name(&note)
            ),
            Undone::Refused(why) => why,
        };
        self.acts
            .answered(id, Some(format!("Undo did not work: {why}")));
        false
    }
}

fn use_folder(
    campaigns: &mut Campaigns,
    package: &EntryRef,
    name: &str,
    folder: &Path,
) -> Result<(), String> {
    let module = crate::library::local_module(folder)?;
    let same = match package.id {
        Some(id) => id == module.id,
        None => {
            let catalogue = Catalogue::load(std::slice::from_ref(&module), None)?;
            catalogue.resolve_ref(package).ok() == Some(module.id)
        }
    };
    if !same {
        return Err(format!(
            "The folder {}/ holds a different package. Choose the folder that holds {name}.",
            file_name(folder)
        ));
    }
    let previous = campaigns.registered_module(module.id).cloned();
    campaigns.restore_module(module.clone(), previous.as_ref())?;
    campaigns.package_refresh = Some(module.path.clone());
    let (name, place) = (module.name.clone(), folder_words(&module.path));
    campaigns.packages.done(
        format!("folder:{}", module.id),
        format!("Recovered “{name}” in {place}/."),
        format!("Undo recover {name} in {place}/"),
        move |campaigns| {
            match &previous {
                Some(old) => campaigns.restore_module(old.clone(), Some(&module))?,
                None => campaigns.unregister_module(&module)?,
            }
            campaigns.package_refresh = Some(module.path.clone());
            Ok(())
        },
    );
    Ok(())
}

/// The only folder beside a known package that holds the package now.
fn relocated_package(module: &Module, registered: &[Module]) -> Option<Module> {
    let known = registered.iter().chain([module]);
    let parents: BTreeSet<_> = known.filter_map(|module| module.path.parent()).collect();
    let folders = parents
        .into_iter()
        .filter_map(|parent| fs::read_dir(parent).ok());
    let folders = folders.flatten().flatten().map(|folder| folder.path());
    let found = folders.filter(|path| !file_name(path).starts_with('.') && *path != module.path);
    let found = found.filter_map(|path| crate::library::local_module(&path).ok());
    let mut found = found.filter(|other| other.id == module.id);
    found.next().filter(|_| found.next().is_none())
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn folder_words(path: &Path) -> String {
    let from = path.parent().and_then(Path::parent);
    let short = from.and_then(|from| path.strip_prefix(from).ok());
    short.unwrap_or(path).display().to_string()
}

#[cfg(any(test, feature = "test-support"))]
#[path = "campaign_content/tests.rs"]
mod tests;
#[cfg(any(test, feature = "test-support"))]
pub use tests::HeldApply;
#[cfg(feature = "test-support")]
pub use tests::applied_changes_reload_the_catalogue_and_failures_are_shown;
