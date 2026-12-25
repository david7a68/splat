//! The package choices of the open campaign, and the review of its imported notes.
use crate::{
    campaigns::Campaigns,
    content_workspace::{
        CampaignDocument, Catalogue, ChoiceWrite, Closure, Dependencies, EntryRef, ModuleIndex,
        PackageSelection, Selection, builtin_manifest, choice_changed, folder_faults,
    },
    design::{self, HasUndo, ResultOrder, count, reader::human_label},
    library::presentation::Section,
    persistence::{Campaign, Module},
    requests::LibraryRepair,
    state_context::StateContext,
};
use splat::character::campaign_package::{self, Applied, Move, Outcome, Proposal, Undone};
use splat::content::{
    Requirements, formats::Readable, layout::FlagKind, list_formats, list_formats::Take,
    package_names::PackageNames, required_references,
};
use splat_content::matching::KeyedNames;
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use uuid::Uuid;

const CHECK_EVERY: Duration = Duration::from_secs(5 * 60);
pub const APPLY_HINT: &str = "Moves update sheets and add D&D Beyond IDs to package notes. Archive unused notes in a separate review.";

pub struct Snapshot {
    file: CampaignDocument,
    catalogue: Arc<Catalogue>,
    closure: Closure,
    dependencies: Dependencies,
    counts: HashMap<Uuid, Counts>,
    moved: HashMap<Uuid, Module>,
    /// The notes of the campaign that Splat cannot read, and why.
    unreadable: Vec<(String, String)>,
    affected: Vec<(Uuid, String)>,
    /// Which notes need what is gone, for each chosen package that is gone.
    needs: HashMap<String, String>,
    /// The entries that the campaign can use: its own, and those of its packages.
    used: usize,
    subtitles: HashMap<Uuid, String>,
    names: HashMap<Option<Uuid>, KeyedNames<Uuid>>,
    listed: Option<Listed>,
    issues: Option<Arc<Issues>>,
}

type ListKey = (Option<Uuid>, String, Section);

/// The entries of one package, search and kind.
struct Listed {
    key: ListKey,
    found: Arc<Found>,
}

#[derive(Default)]
pub struct Found {
    pub ids: Arc<Vec<Uuid>>,
    /// The kinds among the entries that match the search.
    pub kinds: Vec<(Section, usize)>,
    /// How many of the entries the DM chose.
    pub chosen: usize,
}

/// What the campaign uses of one package after an act.
enum Choose {
    Nothing,
    All,
    Only(Vec<Uuid>),
}

/// The choices that an earlier Splat kept as a draft and did not save.
#[derive(Default)]
enum Old {
    #[default]
    None,
    /// The draft holds the same choices.
    Kept(OldDraft),
    /// The draft does not hold these choices yet.
    Changed(OldDraft),
    /// Nothing is left. The draft can go.
    Settled,
}

impl Old {
    fn take(&mut self) -> Option<OldDraft> {
        match std::mem::take(self) {
            Self::Kept(old) | Self::Changed(old) => Some(old),
            other => {
                *self = other;
                None
            }
        }
    }
}

struct OldDraft {
    work: OldChoices,
    /// The choices that are not in the file, and that Splat can write now.
    left: Vec<OldChoice>,
    /// The packages in `left` whose choice in the file changed after the draft began.
    changed: Vec<String>,
    /// The packages that Splat cannot find now, or an entry of their choice.
    waiting: Vec<String>,
}

struct OldChoice {
    package: EntryRef,
    id: Uuid,
    name: String,
    choose: Choose,
}

impl OldDraft {
    /// None: the file has all its choices.
    fn read(work: OldChoices, snapshot: &Snapshot) -> Option<Self> {
        let (before, choices, _) = &work;
        // The order of the entries is no choice.
        let key = |entry: &EntryRef| format!("{:?}", entry.target());
        let entries = |choice: &PackageSelection| match &choice.selection {
            Selection::All => None,
            Selection::Selected { entries } => {
                Some(entries.iter().map(key).collect::<BTreeSet<_>>())
            }
        };
        let (mut left, mut changed, mut waiting) = (Vec::new(), Vec::new(), Vec::new());
        let mut seen = BTreeSet::new();
        for choice in before.iter().chain(choices) {
            let package = &choice.package;
            if !seen.insert(package.label()) {
                continue;
            }
            let id = snapshot.package(package).map(|module| module.id);
            let of = |list: &[PackageSelection]| {
                let same = |other: &&PackageSelection| {
                    other.package == *package || id.is_some() && other.package.id == id
                };
                list.iter().find(same).map(entries)
            };
            let (was, wanted, now) = (of(before), of(choices), of(&snapshot.file.selections));
            if wanted == was || wanted == now {
                continue;
            }
            let mut wanted = choices.iter().filter(|other| other.package == *package);
            let choose = match wanted.next().map(|choice| &choice.selection) {
                None => Some(Choose::Nothing),
                Some(Selection::All) => Some(Choose::All),
                Some(Selection::Selected { entries }) => {
                    let entries = entries.iter();
                    let ids = entries.map(|entry| snapshot.catalogue.resolve_ref(entry).ok());
                    ids.collect::<Option<_>>().map(Choose::Only)
                }
            };
            let Some((id, choose)) = id.zip(choose) else {
                waiting.push(choice.display_name().to_owned());
                continue;
            };
            let name = snapshot.catalogue.package_name(id);
            if now != was {
                changed.push(name.clone());
            }
            let package = package.clone();
            left.push(OldChoice {
                package,
                id,
                name,
                choose,
            });
        }
        (!left.is_empty() || !waiting.is_empty()).then_some(Self {
            work,
            left,
            changed,
            waiting,
        })
    }

    fn words(&self) -> String {
        let names = self.left.iter().map(|old| &old.name).chain(&self.waiting);
        let names: Vec<_> = names.map(String::as_str).collect();
        let mut words = format!(
            "Splat has choices that you did not save: {}.",
            names.join(", ")
        );
        let changed = self.changed.join(", ");
        words += &match self.changed.len() {
            0 => String::new(),
            1 => format!(
                " The choice for {changed} changed in Campaign.md since then. “Use them” replaces it."
            ),
            _ => format!(
                " The choices for {changed} changed in Campaign.md since then. “Use them” replaces them."
            ),
        };
        let waiting = self.waiting.join(", ");
        words += &match self.waiting.len() {
            0 => String::new(),
            1 => format!(" {waiting} waits until Splat finds the package and its entries."),
            _ => format!(" {waiting} wait until Splat finds the packages and their entries."),
        };
        words
    }
}

/// A package with an Undo history, and the words of its task that Splat last read or wrote.
struct Past {
    package: (Option<Uuid>, String),
    words: String,
}

impl Past {
    fn words(
        package: &(Option<Uuid>, String),
        file: &CampaignDocument,
        packages: &Readable,
    ) -> String {
        file.words((package.0, &package.1), packages)
    }

    /// The name of its acts.
    fn object((id, name): &(Option<Uuid>, String)) -> String {
        id.map_or_else(|| name.clone(), |id| id.to_string())
    }
}

/// The choices that the draft began with, and its choices. The third value is not used.
type OldChoices = (
    Vec<PackageSelection>,
    Vec<PackageSelection>,
    BTreeMap<Uuid, ()>,
);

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

    /// What the campaign uses of the package.
    pub fn uses(&self) -> String {
        match (self.checked, self.total) {
            (true, _) => "Whole package".into(),
            (false, 0) => "No entries yet".into(),
            (false, total) => design::chosen_count(self.ticked - self.required, total, ""),
        }
    }

    /// The same, with the size of a whole package or the count of required entries. A narrow list has
    /// room for this much.
    pub fn detail(&self) -> String {
        let more = match (self.checked, self.total, self.required) {
            (true, 0, _) => "empty".to_owned(),
            (true, total, _) => design::grouped_number(total),
            (false, _, 0) => return self.uses(),
            (false, _, required) => format!("{required} required"),
        };
        format!("{} · {more}", self.uses())
    }
}

pub struct EntryRow {
    pub name: String,
    pub subtitle: String,
    pub path: String,
    /// `Needed by 13 entries`, and the names of the entries.
    pub needed: Option<(String, String)>,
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

fn stay_words(stays: usize) -> String {
    let need = match stays {
        1 => "need it",
        _ => "need them",
    };
    let stay = count(stays, "entry stays", "entries stay");
    format!("{stay}, because other entries {need}.")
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
        let unreadable = folder.flat_map(|folder| folder_faults(folder));
        let mut snapshot = Self {
            used: 0,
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
        snapshot.read_choices();
        snapshot
    }

    /// The choices in the file changed.
    fn read_choices(&mut self) {
        let catalogue = &self.catalogue;
        let closure = catalogue.closure(&self.file.selections, self.file.campaign.id);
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
        let choices = self.file.selections.iter();
        let gone = choices.filter(|choice| self.package(&choice.package).is_none());
        let needs = gone.filter_map(|choice| {
            let words = closure.needs_missing(&self.catalogue, &choice.selection)?;
            Some((choice.package.label(), words))
        });
        self.needs = needs.collect();
        self.closure = closure;
        (self.listed, self.issues) = (None, None);
        self.count_used();
    }

    fn count_used(&mut self) {
        let entries = &self.catalogue.entries;
        let builtin = builtin_manifest().id;
        let used = self
            .closure
            .direct
            .iter()
            .chain(self.closure.required.keys());
        let used = used.filter(|id| {
            let item = &entries[id];
            let source = item.owner == builtin && item.entry.kind == "reference";
            !item.private && item.entry.kind != "package" && !source
        });
        let own = entries.values().filter(|item| {
            let entry = &item.entry;
            let page = entry.kind == "campaign" || crate::library::has_own_page(entry);
            item.private && !page && !campaign_package::is_manifest(entry)
        });
        self.used = own.count() + self.unreadable.len() + used.count();
    }

    fn chosen(&self, package: Uuid) -> Option<&Selection> {
        let mut choices = self.file.selections.iter();
        let choice = choices.find(|choice| choice.package.id == Some(package))?;
        Some(&choice.selection)
    }

    /// The chosen entries of a package, with another answer for some of them.
    fn chosen_with(&self, package: Uuid, answer: impl Fn(Uuid) -> Option<bool>) -> Vec<Uuid> {
        let mut modules = self.catalogue.modules.iter();
        let module = modules.find(|module| module.id == package);
        let entries = module.into_iter().flat_map(|module| &module.entries);
        let chosen = entries.copied().filter(|id| {
            let now = || self.closure.direct.contains(id);
            self.catalogue.selectable(*id) && answer(*id).unwrap_or_else(now)
        });
        chosen.collect()
    }

    /// What the campaign needs when it chooses only these entries of the package.
    fn closure_with(&self, package: Uuid, entries: &[Uuid]) -> Closure {
        let mut selections = self.file.selections.clone();
        for choice in &mut selections {
            if choice.package.id == Some(package) {
                let entries = entries.iter().copied().map(EntryRef::id).collect();
                choice.selection = Selection::Selected { entries };
            }
        }
        self.catalogue.closure(&selections, self.file.campaign.id)
    }

    /// Who needs this entry when it is not chosen: `13 entries need`, or `Ash needs`.
    fn needed_without(&mut self, id: Uuid) -> Option<String> {
        let direct = self.closure.direct.contains(&id);
        let tick = |page: &mut Self, checked| {
            let (catalogue, closure) = (&page.catalogue, &mut page.closure);
            page.dependencies.tick(catalogue, closure, id, checked);
        };
        if direct {
            tick(self, false);
        }
        let users = self.closure.required.get(&id).cloned();
        if direct {
            tick(self, true);
        }
        let users = users?;
        Some(match users.len() {
            1 => format!("{} needs", users.first()?),
            many => format!("{many} entries need"),
        })
    }

    /// The file has this text now, after one act.
    fn wrote(&mut self, text: &str, tick: Option<(Uuid, bool)>) -> Result<(), String> {
        self.file.wrote(text, &self.catalogue)?;
        match tick {
            Some((id, checked)) => self.tick(id, checked),
            None => self.read_choices(),
        }
        Ok(())
    }

    fn tick(&mut self, id: Uuid, checked: bool) {
        (self.issues, self.listed) = (None, None);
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
        self.count_used();
    }

    fn package(&self, reference: &EntryRef) -> Option<&ModuleIndex> {
        let id = self.catalogue.resolve_ref(reference).ok()?;
        self.catalogue.modules.iter().find(|module| module.id == id)
    }

    fn missing_name(&self, campaigns: &Campaigns, choice: &PackageSelection) -> String {
        let id = choice.package.id;
        let registered = id.filter(|id| campaigns.registered_module(*id).is_some());
        registered.map_or_else(
            || {
                let known = id.and_then(|id| campaigns.unregistered_module(id));
                let known = known.map(|module| module.name.clone());
                known.unwrap_or_else(|| choice.display_name().to_owned())
            },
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
    pub rows: Arc<[Proposal]>,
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
    pub kind: Section,
    pub choices_written: bool,
    pasts: Vec<Past>,
    old: Old,
    active: Option<Campaign>,
    pending: Option<mpsc::Receiver<Result<Snapshot, String>>>,
    snapshot: Option<Snapshot>,
    /// The registered packages of the last reading. Every page can change them.
    modules: Vec<Module>,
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
            (self.snapshot, self.module, self.old) = (None, None, Old::None);
            self.search.clear();
            self.kind = Section::All;
            self.reload(ctx, campaigns);
        } else if self.refresh_pending || self.modules != campaigns.modules() {
            self.reload(ctx, campaigns);
        }
        self.take_load(campaigns);
        if let Some(drafts) = drafts {
            self.recover(drafts);
        }
        Some(active)
    }

    /// Read the files again. The last reading stays on screen until then.
    pub fn reload(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        let Some(campaign) = campaigns.active_campaign() else {
            return;
        };
        self.active = Some(campaign.clone());
        self.refresh_pending = false;
        self.review.checked_at = None;
        self.error = None;
        let modules = campaigns.modules().to_vec();
        self.modules.clone_from(&modules);
        let unregistered = campaigns.unregistered_modules().to_vec();
        let load = move || load_snapshot(&campaign, &modules, &unregistered);
        self.pending = Some(ctx.background(load));
    }

    fn take_load(&mut self, campaigns: &Campaigns) {
        let Some(pending) = &self.pending else {
            return;
        };
        let loaded = match pending.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            loaded => loaded.unwrap_or_else(|_| Err("Loading stopped. Try again.".into())),
        };
        self.pending = None;
        match loaded {
            Err(error) => (self.error, self.snapshot) = (Some(error), None),
            Ok(new) => {
                campaigns.remember_campaign_document(&new.file);
                self.compare(&new.file, new.catalogue.packages());
                // The page starts at a package. The needed entries come after all packages.
                let known = |id: &Uuid| new.counts.contains_key(id);
                let first = |module: &&ModuleIndex| !module.private;
                let open = self.module.filter(known);
                let first = new.catalogue.modules.iter().find(first);
                if open.is_none() && (self.snapshot.is_none() || self.module.is_some()) {
                    self.module = first.map(|module| module.id);
                }
                self.snapshot = Some(new);
                self.read_old();
            }
        }
    }

    /// The first reading of the campaign. A later one leaves the lists on screen.
    pub fn first_loading(&self) -> bool {
        self.pending.is_some() && self.snapshot.is_none()
    }

    pub fn ready(&self) -> bool {
        self.snapshot.is_some()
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

    fn current(&mut self) -> Result<&mut Snapshot, String> {
        let wait = || "Wait for the campaign to load.".to_owned();
        self.snapshot.as_mut().ok_or_else(wait)
    }

    /// Splat read the file. The history of a package ends when its task has other words than
    /// Splat last read or wrote.
    fn compare(&mut self, file: &CampaignDocument, packages: &Readable) {
        let acts = &mut self.acts;
        self.pasts.retain(|past| {
            let same = Past::words(&past.package, file, packages) == past.words;
            if !same {
                acts.end(Past::object(&past.package));
            }
            same
        });
    }

    fn read_again(&mut self) -> Result<CampaignDocument, String> {
        let snapshot = self.current()?;
        let (now, catalogue) = (snapshot.file.again()?, Arc::clone(&snapshot.catalogue));
        self.compare(&now, catalogue.packages());
        Ok(now)
    }

    /// Write one act on the choice of a package. The page then shows the file as written.
    fn write(
        &mut self,
        package: (Option<Uuid>, &str),
        choose: &Choose,
        tick: Option<(Uuid, bool)>,
        names: &PackageNames,
    ) -> Result<ChoiceWrite, String> {
        let now = self.read_again();
        let snapshot = self.current()?;
        let catalogue = Arc::clone(&snapshot.catalogue);
        let own = |id: Uuid| {
            let entry = catalogue.entries.get(&id);
            entry.is_some_and(|item| Some(item.owner) == package.0) && catalogue.selectable(id)
        };
        let own: &dyn Fn(Uuid) -> bool = &own;
        let take = match choose {
            Choose::Nothing => Take::Nothing,
            Choose::All => Take::All,
            Choose::Only(entries) => Take::Only { entries, own },
        };
        // The file can have other words since the page read it, but not about this package.
        let same = now.as_ref().is_ok_and(|now| now.text == snapshot.file.text);
        let written = now.and_then(|now| {
            if !same && now.task(package, names)? != snapshot.file.task(package, names)? {
                return Err(choice_changed(package.1));
            }
            now.take(package, take, catalogue.links(), names)
        });
        match &written {
            Ok(write) => self.wrote(&write.text.clone(), tick.filter(|_| same)),
            Err(_) => self.refresh_pending = true,
        }
        written
    }

    fn wrote(&mut self, text: &str, tick: Option<(Uuid, bool)>) {
        // A reading that began before the act has the older choices.
        self.refresh_pending |= self.pending.take().is_some();
        if let Some(snapshot) = &mut self.snapshot {
            self.refresh_pending |= snapshot.wrote(text, tick).is_err();
            for past in &mut self.pasts {
                past.words =
                    Past::words(&past.package, &snapshot.file, snapshot.catalogue.packages());
            }
        }
        self.read_old();
        self.review.checked_at = None;
        self.choices_written = true;
    }

    /// Say what an act on a package did, with its Undo.
    fn did(
        &mut self,
        mut write: ChoiceWrite,
        package: (Option<Uuid>, String),
        words: String,
        undo: String,
    ) {
        let object = Past::object(&package);
        self.pasts
            .retain(|past| past.package.0 != package.0 || past.package.1 != package.1);
        if let Some(snapshot) = &self.snapshot {
            let words = Past::words(&package, &snapshot.file, snapshot.catalogue.packages());
            self.pasts.push(Past { package, words });
        }
        self.acts.swap(object, words, undo, move |page| {
            let swapped = page.read_again().and_then(|now| {
                let names = page.current()?.catalogue.package_names();
                write.swap(now, &names)
            });
            match &swapped {
                Ok(()) => page.wrote(&write.text, None),
                Err(_) => page.refresh_pending = true,
            }
            swapped
        });
    }

    /// What waits in an old draft, and whether the DM can use some of it now.
    pub fn old_draft(&self) -> Option<(String, bool)> {
        match &self.old {
            Old::Kept(old) | Old::Changed(old) => Some((old.words(), !old.left.is_empty())),
            Old::None | Old::Settled => None,
        }
    }

    /// The tasks of all these packages have the words that the page shows. Each write reads the
    /// file again, so this comes before the first one.
    fn as_shown(&mut self, left: &[OldChoice], names: &PackageNames) -> Result<(), String> {
        let now = self.read_again()?;
        let shown = self.current()?;
        let mut faults = Vec::new();
        for old in left {
            let package = (Some(old.id), old.name.as_str());
            match (now.task(package, names), shown.file.task(package, names)) {
                (Err(why), _) => faults.push(why),
                (now, shown) if now != shown => faults.push(choice_changed(&old.name)),
                _ => {}
            }
        }
        match faults.is_empty() {
            true => Ok(()),
            false => Err(format!("{} Nothing was changed.", faults.join(" "))),
        }
    }

    /// Write the choices that Splat can write now. The others wait in the draft.
    pub fn use_old_draft(&mut self) {
        let names = match self.current() {
            Ok(snapshot) => snapshot.catalogue.package_names(),
            Err(why) => return self.acts.refuse(why),
        };
        let Some(old) = self.old.take() else { return };
        let mut work = old.work;
        if let Err(why) = self.as_shown(&old.left, &names) {
            self.acts.refuse(why);
            self.refresh_pending = true;
            return self.keep_old(work);
        }
        for old in old.left {
            match self.write((Some(old.id), &old.name), &old.choose, None, &names) {
                Ok(write) => {
                    work.0.retain(|choice| choice.package != old.package);
                    work.1.retain(|choice| choice.package != old.package);
                    if write.changed() {
                        let words = format!("Changed the choice for “{}”.", old.name);
                        let undo = format!("Undo change to {}", old.name);
                        self.did(write, (Some(old.id), old.name), words, undo);
                    }
                }
                Err(why) => {
                    self.acts.refuse(why);
                    break;
                }
            }
        }
        self.keep_old(work);
    }

    pub fn discard_old_draft(&mut self) {
        let Some(OldDraft { work, .. }) = self.old.take() else {
            return;
        };
        self.old = Old::Settled;
        self.acts.done(
            "old draft",
            "Discarded the choices that were not saved.",
            "Undo discard of package choices",
            move |page| {
                page.current()?;
                page.keep_old(work.clone());
                Ok(())
            },
        );
    }

    fn keep_old(&mut self, work: OldChoices) {
        if let Some(snapshot) = &self.snapshot {
            self.old = OldDraft::read(work, snapshot).map_or(Old::Settled, Old::Changed);
        }
    }

    /// The file or the packages changed.
    fn read_old(&mut self) {
        if self.snapshot.is_some()
            && let Some(old) = self.old.take()
        {
            self.keep_old(old.work);
        }
    }

    pub fn recover(&mut self, drafts: &mut Drafts) {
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
        if !here || self.snapshot.is_none() {
            return;
        }
        let (claim, work) = drafts.claim::<OldChoices>(&self.editor, Kind::PACKAGE_CHOICES);
        if let Some(work) = work {
            self.keep_old(work);
        }
        self.old = match std::mem::take(&mut self.old) {
            Old::Settled => {
                claim.resolved(drafts);
                Old::None
            }
            Old::Kept(old) if claim.is_open(drafts) => {
                claim.unchanged(drafts);
                Old::Kept(old)
            }
            Old::Changed(old) | Old::Kept(old) => {
                claim.update(drafts, &old.work);
                Old::Kept(old)
            }
            Old::None => {
                claim.unchanged(drafts);
                Old::None
            }
        };
    }
}

/// Which packages and entries the campaign uses.
impl CampaignContent {
    /// How many entries the campaign can use, as the Library counts them.
    pub fn context(&self) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        Some(count(snapshot.used, "entry", "entries"))
    }

    pub fn package_rows(&self) -> Vec<PackageRow> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let packages = snapshot.catalogue.modules.iter();
        let rows = packages.filter(|package| !package.private).map(|package| {
            let chosen = snapshot.chosen(package.id);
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
                chosen: chosen.is_some(),
                checked: chosen == Some(&Selection::All),
            }
        });
        rows.collect()
    }

    pub fn toggle_package(&mut self, package: Uuid, on: bool) {
        let (choose, words, verb) = match on {
            true => (Choose::All, "Using", "use"),
            false => (Choose::Nothing, "Cleared", "clear"),
        };
        self.choose(package, choose, None, |name| {
            (format!("{words} “{name}”."), format!("Undo {verb} {name}"))
        });
    }

    /// Choose or clear the entries on the list.
    pub fn choose_found(&mut self, package: Uuid, on: bool) {
        let found = self.found();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let ids: BTreeSet<_> = found.ids.iter().copied().collect();
        let entries = snapshot.chosen_with(package, |id| ids.contains(&id).then_some(on));
        if !on && found.chosen > 0 {
            // Without this, a clear that takes nothing away ends the choice of the whole package.
            let needed = snapshot.closure_with(package, &entries).required;
            let mut chosen = ids.intersection(&snapshot.closure.direct);
            if chosen.all(|id| needed.contains_key(id)) {
                return self.acts.refuse(stay_words(found.chosen));
            }
        }
        let (changed, verb) = match on {
            true => (ids.len() - found.chosen, "Chose"),
            false => (found.chosen, "Cleared"),
        };
        let changed = count(changed, "entry", "entries");
        self.choose(package, Choose::Only(entries), None, |name| {
            let words = format!("{verb} {changed} of “{name}”.");
            (words, format!("Undo change to {name}"))
        });
    }

    fn choose(
        &mut self,
        package: Uuid,
        choose: Choose,
        tick: Option<(Uuid, bool)>,
        words: impl FnOnce(&str) -> (String, String),
    ) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let label = snapshot.catalogue.package_label(package);
        let name = snapshot.catalogue.package_name(package);
        let whole = snapshot.chosen(package) == Some(&Selection::All);
        let mut cleared = match &choose {
            Choose::All => Vec::new(),
            Choose::Nothing | Choose::Only(_) => snapshot.chosen_with(package, |_| None),
        };
        if let Choose::Only(entries) = &choose {
            let kept: BTreeSet<_> = entries.iter().collect();
            cleared.retain(|id| !kept.contains(id));
        }
        let names = snapshot.catalogue.package_names();
        let write = match self.write((Some(package), &name), &choose, tick, &names) {
            Err(why) => return self.acts.refuse(why),
            Ok(write) if !write.changed() => {
                // The page showed a choice that the file does not have, so it reads the files again.
                self.refresh_pending = true;
                return;
            }
            Ok(write) => write,
        };
        let (mut words, undo) = words(&label);
        let required = |id: &&Uuid| {
            let snapshot = self.snapshot.as_ref();
            snapshot.is_some_and(|snapshot| snapshot.closure.required.contains_key(id))
        };
        let stays = cleared.iter().filter(required).count();
        if whole && matches!(choose, Choose::Only(_)) {
            words += &format!(
                " {label} now uses individual choices. Entries that you add later are not included."
            );
        }
        if stays > 0 {
            words += &format!(" {}", stay_words(stays));
        }
        self.did(write, (Some(package), name), words, undo);
    }

    pub fn toggle_entry(&mut self, package: Uuid, id: Uuid, checked: bool) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let direct = snapshot.closure.direct.contains(&id);
        let name = snapshot.catalogue.entries[&id].entry.name.clone();
        if !checked && let Some(need) = snapshot.needed_without(id) {
            return self.acts.refuse(format!("{name} stays: {need} it."));
        }
        if direct == checked {
            return;
        }
        let whole = snapshot.chosen(package) == Some(&Selection::All);
        let entries = snapshot.chosen_with(package, |other| (other == id).then_some(checked));
        let (words, verb) = match checked {
            true => ("Using", "use"),
            false => ("Cleared", "clear"),
        };
        let tick = (!whole).then_some((id, checked));
        self.choose(package, Choose::Only(entries), tick, |_| {
            (format!("{words} “{name}”."), format!("Undo {verb} {name}"))
        });
    }

    pub fn needed_count(&self) -> usize {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or(0, |snapshot| snapshot.closure.required.len())
    }

    /// The entries of the open package that match the search and the kind, or the needed entries.
    pub fn found(&mut self) -> Arc<Found> {
        let key = (self.module, self.search.to_lowercase(), self.kind);
        let Some(snapshot) = &mut self.snapshot else {
            return Arc::default();
        };
        if let Some(listed) = snapshot.listed.as_ref().filter(|last| last.key == key) {
            return listed.found.clone();
        }
        let entries = &snapshot.catalogue.entries;
        let section = |id: &Uuid| Section::for_entry(&entries[id].entry);
        let names = snapshot.names.get(&key.0);
        let found = names.map(|names| names.holding(&key.1).copied().collect());
        let mut ids: Vec<Uuid> = found.unwrap_or_default();
        let mut each = HashMap::<_, usize>::new();
        for id in &ids {
            *each.entry(section(id)).or_default() += 1;
        }
        let groups = Section::GROUPS.iter().flat_map(|(_, sections)| *sections);
        let kinds = groups.map(|kind| (*kind, each.get(kind).copied().unwrap_or_default()));
        let open = |kind| kind == key.2 && kind != Section::All;
        let kinds = kinds.filter(|(kind, count)| *count > 0 || open(*kind));
        let kinds: Vec<_> = kinds.collect();
        if key.2 != Section::All {
            ids.retain(|id| section(id) == key.2);
        }
        ids.sort_by_cached_key(|id| (entries[id].entry.name.to_lowercase(), *id));
        let direct = &snapshot.closure.direct;
        let chosen = ids.iter().filter(|id| direct.contains(id)).count();
        let ids = Arc::new(ids);
        let found = Arc::new(Found { ids, kinds, chosen });
        snapshot.listed = Some(Listed {
            key,
            found: found.clone(),
        });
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
            let words = match &names[..] {
                [one] => format!("Needed by {one}"),
                _ => format!("Needed by {} entries", users.len()),
            };
            (words, format!("Needed by {}{more}", names.join(", ")))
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
                    format!("{name} is not in your packages. It was in {from}/."),
                    known.map(|known| ("Add it again", known.path.clone())),
                ),
                (_, Some(from)) => (
                    format!("Splat cannot find {name}. It was in {from}/."),
                    None,
                ),
                (_, None) => (format!("Splat cannot find {name}."), None),
            };
            if let Some(needs) = snapshot.needs.get(&choice.package.label()) {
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
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(choice) = snapshot.file.selections.get(index) else {
            return;
        };
        let (id, name) = (choice.package.id, snapshot.missing_name(campaigns, choice));
        let names = snapshot.catalogue.package_names();
        match self.write((id, &name), &Choose::Nothing, None, &names) {
            Err(why) => self.acts.refuse(why),
            Ok(write) => self.did(
                write,
                (id, name.clone()),
                format!("Removed “{name}” from this campaign."),
                format!("Undo remove {name}"),
            ),
        }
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
            Act::Apply(_) => ResultOrder::step(HasUndo::Later),
            Act::Undo(id, _) => *id,
        });
        let receiver = ctx.background(move || {
            let destinations =
                || crate::content_workspace::destinations(&campaign.path, campaign.id, &modules);
            let records = match &campaign.dndbeyond_campaign_id {
                None => Ok(Vec::new()),
                Some(remote) => crate::hermetic::character_cache()
                    .and_then(|cache| cache.load_all(campaign.id, remote)),
            };
            let done = match (act, &records) {
                (Some(Act::Undo(_, applied)), _) => Some(Change::Undone(applied.undo())),
                (Some(Act::Apply(chosen)), Ok(records)) => destinations().ok().map(|to| {
                    let applied = campaign_package::apply(&campaign.path, &to, records, &chosen);
                    Change::Applied(applied)
                }),
                _ => None,
            };
            let check = |records: Vec<_>| {
                campaign_package::check(&campaign.path, &destinations()?, &records)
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
            Ok(mut rows) => {
                rows.sort_by_key(|change| change.blocked.is_some());
                let keys: BTreeSet<_> = rows.iter().map(|change| &change.key).collect();
                review.declined.retain(|key| keys.contains(key));
                let mut names = BTreeSet::new();
                let again = rows.iter().filter(|change| !names.insert(&change.name));
                review.repeated = again.map(|change| change.name.clone()).collect();
                (rows.into(), None)
            }
            Err(why) => (Arc::default(), Some(why)),
        };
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
        let (mut left, mut stale) = (String::new(), 0);
        for line in applied.lines() {
            match &line.outcome {
                Outcome::Stale => stale += 1,
                Outcome::NotDone {
                    reason,
                    added,
                    archived,
                } => {
                    let name = &line.proposal.name;
                    left += &format!(" Splat could not finish the change to {name}. {reason}");
                    if let Some(path) = added {
                        let file = file_name(path);
                        left += &format!(" Splat added the D&D Beyond data to {file}.");
                    }
                    if let Some(path) = archived {
                        left += &format!(" Its note is archived at {}.", file_name(path));
                    }
                }
                Outcome::Moved | Outcome::Removed { .. } => {}
            }
        }
        if stale > 0 {
            let changes = count(stale, "change", "changes");
            left += &format!(" Splat skipped {changes} because the review is out of date.");
        }
        let clean = done == applied.lines().len() && applied.not_known().is_none();
        if applied.undoable() {
            self.acts.changed(LEFT);
            self.acts
                .done_at(id, "apply", words, "Undo apply", move |page| {
                    if page.review.checking() {
                        return Err("Wait for the check to finish.".into());
                    }
                    page.acts.wait(id);
                    page.undo_apply = Some((id, applied.clone()));
                    Ok(())
                });
            if !left.is_empty() {
                self.acts.warn(LEFT, left.trim_start());
            }
        } else if applied.wrote() {
            self.acts.changed(LEFT);
            words += &format!("{left} It has no Undo: a file changed at the same time.");
            self.acts.warn("apply", words);
        } else {
            self.acts.refuse(words + &left);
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
                self.acts.changed(LEFT);
                if left.is_empty() {
                    self.acts.say("apply", words.trim_end());
                } else {
                    self.acts.warn("apply", words);
                }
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

/// What an Apply left undone. Its warning stays beside the packages, apart from the Undo.
const LEFT: &str = "apply left";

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
