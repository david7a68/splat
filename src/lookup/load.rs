//! Builds the content index from the folders, and follows changed files without a full load.
use super::*;
use crate::library::{FileId, OwnerKey};
use splat::content::{Requirements, links, required_references};

type NameOrder = (Vec<(String, u64)>, String, Uuid);

/// What follows from the items alone.
#[derive(Default)]
pub(super) struct Tables {
    /// The name-order rank of each position, when a followed file broke that order.
    pub order: Option<Vec<u32>>,
    pub locations: HashMap<FileId, usize>,
    pub by_id: HashMap<Uuid, usize>,
    pub by_key: HashMap<String, usize>,
    pub key_files: HashMap<String, Vec<usize>>,
    pub id_files: HashMap<Uuid, Vec<usize>>,
    pub spells: Vec<usize>,
    pub creatures: Vec<usize>,
    pub files: HashMap<String, Vec<usize>>,
    pub link_names: HashMap<String, Vec<usize>>,
    pub by_lower: HashMap<String, Vec<usize>>,
    /// Every name and alias in order, for the first letters of a name.
    pub starts: Vec<(String, usize)>,
    pub sections: HashMap<String, Vec<usize>>,
    pub world: imbl::Vector<usize>,
}

impl Tables {
    pub(super) fn of(index: &ContentIndex) -> Self {
        let items = &index.items;
        let mut t = Self::default();
        let once = |rows: &mut Vec<usize>, at| {
            if rows.last() != Some(&at) {
                rows.push(at);
            }
        };
        for (at, item) in items.iter().enumerate() {
            let entry = &item.entry;
            t.by_id.insert(entry.id, at);
            t.by_lower.entry(item.lower.clone()).or_default().push(at);
            if item.searched() {
                let section = item.section.label().to_lowercase();
                t.sections.entry(section).or_default().push(at);
            }
            if let Some(key) = &entry.key {
                t.by_key.insert(key.clone(), at);
            }
            match entry.kind.as_str() {
                "spell" => t.spells.push(at),
                "creature" => t.creatures.push(at),
                _ => {}
            }
            if item.in_world() {
                t.world.push_back(at);
            }
            if item.is_heading() {
                continue;
            }
            let add = |files: &mut Vec<usize>| {
                if !files
                    .iter()
                    .any(|&other| items[other].entry.path == entry.path)
                {
                    files.push(at);
                }
            };
            add(t.id_files.entry(entry.id).or_default());
            if let Some(key) = &entry.key {
                add(t.key_files.entry(key.clone()).or_default());
            }
            for name in links::names_of(entry) {
                once(t.link_names.entry(name).or_default(), at);
            }
            let aliases = || world::aliases(entry).into_iter().map(str::to_lowercase);
            if item.private {
                let [stem, path] = item.file_keys();
                t.files.entry(stem).or_default().push(at);
                if entry.path.contains('/') {
                    t.files.entry(path).or_default().push(at);
                }
                for alias in aliases() {
                    once(t.files.entry(alias).or_default(), at);
                }
            }
            if item.note_role() != Some(Role::Transcript) {
                t.starts.push((item.lower.clone(), at));
                if item.in_world() {
                    t.starts.extend(aliases().map(|alias| (alias, at)));
                }
            }
            let owner = if item.private {
                index.campaign.as_ref().map(|c| OwnerKey::Campaign(c.id))
            } else if item.is_builtin() {
                None
            } else {
                index
                    .package_owners
                    .get(&entry.id)
                    .map(|&id| OwnerKey::Package(id))
            };
            if let Some(owner) = owner {
                t.locations.insert((owner, entry.path.clone()), at);
            }
        }
        t.starts.sort_unstable();
        t
    }
}

impl Item {
    pub(super) fn name_order(&self) -> NameOrder {
        (
            crate::library::natural_key(&self.lower),
            self.lower.clone(),
            self.entry.id,
        )
    }

    fn spelling(&self, words: &mut crate::spelling::Vocabulary, add: bool) {
        if !self.is_builtin()
            && (!self.private
                || self.in_world()
                || matches!(self.entry.kind.as_str(), "creature" | "character"))
        {
            words.change(&self.entry, !self.private, add);
        }
    }

    fn indexed_body(&self) -> Option<&Entry> {
        (self.source == Source::Entry && !self.in_world()).then_some(&self.entry)
    }
}

/// One changed file, read again.
enum Read {
    Gone(usize),
    Note(Box<Note>),
}

struct Note {
    at: Option<usize>,
    item: Item,
    errors: Vec<String>,
    file: PathBuf,
    stamp: Option<world::Stamp>,
}

fn has_link_mapping(value: &serde_yaml_ng::Value) -> bool {
    match value {
        serde_yaml_ng::Value::Mapping(mapping) => {
            mapping.contains_key("link") || mapping.values().any(has_link_mapping)
        }
        serde_yaml_ng::Value::Sequence(values) => values.iter().any(has_link_mapping),
        serde_yaml_ng::Value::Tagged(tagged) => has_link_mapping(&tagged.value),
        _ => false,
    }
}

fn requirements(entry: &Entry) -> Option<Vec<Reference>> {
    match required_references(entry) {
        Requirements::Known(references) => Some(references),
        Requirements::Unknown(_) => None,
    }
}

/// The names of the headings that have items of their own.
fn heading_items(item: &Item) -> Vec<String> {
    if !item.is_note() {
        return Vec::new();
    }
    let mut headings = world::headings(&item.entry.body);
    headings.retain(|heading| !heading.eq_ignore_ascii_case(&item.entry.name));
    headings
}

/// No other note can tell the two apart: the same names, place, groups, type and date.
fn same_identity(a: &Item, b: &Item) -> bool {
    let fields = |item: &Item, key: &str| {
        let world = item.entry.fields.get("splat_world");
        world.and_then(|world| world.get(key)).cloned()
    };
    let (x, y) = (&a.entry, &b.entry);
    (x.id, &x.name, &x.path, &x.key) == (y.id, &y.name, &y.path, &y.key)
        && links::names_of(x) == links::names_of(y)
        && links::copy_origin(x) == links::copy_origin(y)
        && world::aliases(x) == world::aliases(y)
        && world::part_of(x) == world::part_of(y)
        && world::world_type(x) == world::world_type(y)
        && world::when(x) == world::when(y)
        && ["in", "home"]
            .iter()
            .all(|key| fields(a, key) == fields(b, key))
        && a.section.label() == b.section.label()
        && a.from_sheet == b.from_sheet
}

pub(super) fn walk_stamps(
    modules: &[Module],
    campaign: Option<&Campaign>,
) -> HashMap<PathBuf, world::Stamp> {
    let mut stamps = HashMap::new();
    for root in campaign
        .map(|c| &c.path)
        .into_iter()
        .chain(modules.iter().map(|m| &m.path))
    {
        world::stamps(root, &mut stamps);
    }
    stamps
}

/// Each file and its stamp at the read. `None` when it changed during the read.
#[derive(Clone, Debug, Default)]
pub(super) struct FilesSeen(pub imbl::HashMap<PathBuf, Option<world::Stamp>>);

impl FilesSeen {
    pub(super) fn around(
        before: &HashMap<PathBuf, world::Stamp>,
        after: &HashMap<PathBuf, world::Stamp>,
    ) -> Self {
        let paths = before.keys().chain(after.keys());
        Self(
            paths
                .map(|path| {
                    let stamp = before.get(path).filter(|&at| after.get(path) == Some(at));
                    (path.clone(), stamp.copied())
                })
                .collect(),
        )
    }

    pub(super) fn changed(&self, now: &HashMap<PathBuf, world::Stamp>) -> Vec<PathBuf> {
        let gone = self
            .0
            .iter()
            .filter(|(path, stamp)| stamp.is_none() || now.get(*path) != stamp.as_ref())
            .map(|(path, _)| path);
        let new = now.keys().filter(|path| !self.0.contains_key(*path));
        let mut changed: Vec<PathBuf> = gone.chain(new).cloned().collect();
        changed.sort();
        changed
    }
}

impl ContentIndex {
    pub fn load(modules: &[Module], campaign: Option<&Campaign>) -> Result<Self, String> {
        Self::load_after(modules, campaign, None)
    }

    pub(super) fn load_after(
        modules: &[Module],
        campaign: Option<&Campaign>,
        before: Option<&Self>,
    ) -> Result<Self, String> {
        let stamps_before = walk_stamps(modules, campaign);
        let catalogue = Catalogue::load(modules, campaign)?;
        let document =
            campaign.and_then(|c| crate::content_workspace::CampaignDocument::load(c).ok());
        let own = || catalogue.entries.values().filter(|entry| entry.private);
        let usable = campaign.map(|campaign| {
            let mut usable: imbl::HashSet<_> = own().map(|entry| entry.entry.id).collect();
            if let Some(document) = &document {
                let closure = catalogue.closure(&document.selections, campaign.id);
                usable.extend(closure.direct);
                usable.extend(closure.required.keys().copied());
            }
            usable.extend(
                catalogue
                    .duplicate_world()
                    .map(|entry| world::note_id(&entry.entry.path)),
            );
            usable
        });
        let builtin = catalogue.modules.first().map(|module| module.id);
        let timeline_folder = document
            .as_ref()
            .and_then(|doc| crate::session_notes::folder_of(doc).ok());
        let sessions_folder = timeline_folder.clone().or_else(|| {
            campaign.map(|campaign| campaign.path.join(crate::session_notes::DEFAULT_FOLDER))
        });
        let scan = campaign
            .zip(sessions_folder.as_deref())
            .map(|(campaign, sessions)| world::scan_after(&campaign.path, sessions, before));
        let session_names = session_names(
            campaign,
            sessions_folder.as_deref(),
            scan.iter()
                .flat_map(|scan| scan.notes.iter().map(|note| note.path.as_str()))
                .chain(own().map(|entry| entry.entry.path.as_str())),
        );
        let mut claimed: HashMap<Uuid, Vec<DuplicateCopy>> = HashMap::new();
        for entry in catalogue.duplicate_world() {
            if let Some(campaign) = campaign {
                let copies = claimed.entry(entry.entry.id).or_default();
                copies.push(DuplicateCopy::campaign(campaign, &entry.entry));
            }
        }
        let mut duplicate_world = BTreeMap::new();
        for group in claimed.values() {
            let group: Arc<[DuplicateCopy]> = group.clone().into();
            for copy in group.iter() {
                duplicate_world.insert(copy.path().to_owned(), group.clone());
            }
        }
        let mut items: Vec<Item> = catalogue
            .entries
            .values()
            .chain(catalogue.duplicate_world())
            .filter(|e| !["package", "campaign", "reference"].contains(&e.entry.kind.as_str()))
            .map(|e| {
                let mut entry = e.entry.clone();
                let duplicate = claimed.contains_key(&entry.id);
                if e.private && entry.kind == "world" && duplicate_world.contains_key(&entry.path) {
                    entry.id = world::note_id(&entry.path);
                }
                let owner = if e.private {
                    CAMPAIGN_OWNER.to_owned()
                } else {
                    catalogue.package_label(e.owner)
                };
                let mut item = entry_item(entry, owner, e.private, duplicate, &session_names);
                item.builtin = (Some(e.owner) == builtin).then_some(BuiltinName::Alone);
                item
            })
            .collect();
        let mut errors = catalogue.errors.clone();
        let mut images = world::Images::default();
        let mut broken_world = Vec::new();
        if let Some(campaign) = campaign
            && let Some(scan) = scan
        {
            let folder = splat::content::read_folder(&campaign.path)?;
            broken_world.extend(
                folder
                    .errors
                    .iter()
                    .map(|error| (error.path.clone(), error.message.clone())),
            );
            let read: HashMap<&str, &Entry> = folder
                .entries
                .iter()
                .map(|entry| (entry.path.as_str(), entry))
                .collect();
            for item in items.iter_mut().filter(|item| item.entry.kind == "world") {
                let same = read.get(item.entry.path.as_str()).is_some_and(|read| {
                    item.private
                        && read.name == item.entry.name
                        && *read.fields == *item.entry.fields
                        && read.body == item.entry.body
                });
                let text = folder.text(&item.entry.path).filter(|_| same);
                finish_world_entry(item, text, &scan.images, &session_names);
            }
            for note in scan.notes {
                errors.extend(property_fault(&note));
                items.extend(note_items(note, &scan.images, &session_names));
            }
            images = scan.images;
        }
        items.sort_by_cached_key(Item::name_order);
        for group in items.chunk_by_mut(|a, b| a.lower == b.lower) {
            let shared = group
                .iter()
                .any(|item| !item.is_builtin() && item.searched());
            for builtin in group.iter_mut().filter_map(|item| item.builtin.as_mut()) {
                *builtin = BuiltinName::of(shared);
            }
        }
        let is_builtin = |e: &&IndexedEntry| Some(e.owner) == builtin && !e.private;
        let mut spelling = crate::spelling::Vocabulary::builtin(
            catalogue
                .entries
                .values()
                .filter(is_builtin)
                .map(|e| &e.entry),
        );
        for e in catalogue.entries.values() {
            if !e.private && Some(e.owner) != builtin && e.entry.kind == "reference" {
                spelling.change(&e.entry, true, true);
            }
        }
        for item in &items {
            item.spelling(&mut spelling, true);
        }
        let generation = next_generation();
        let owners = catalogue.entries.iter().map(|(id, e)| (*id, e.owner));
        let mut index = Self {
            campaign: campaign.cloned(),
            timeline_folder,
            modules: modules.to_vec(),
            items: items.into_iter().map(Arc::new).collect(),
            usable,
            package_owners: owners.collect(),
            duplicate_world,
            errors,
            generation,
            link_generation: generation,
            images: Arc::new(images),
            spelling,
            broken_world,
            session_names: Arc::new(session_names),
            ..Default::default()
        };
        index.tables = Arc::new(Tables::of(&index));
        let roots: HashMap<_, _> = modules.iter().map(|m| (m.id, m.path.as_path())).collect();
        index.bodies = Arc::new(crate::body_search::Bodies::new(
            index.items.iter().enumerate().filter_map(|(at, item)| {
                let entry = item.indexed_body()?;
                let root = match index.folder_of(at) {
                    Folder::Builtin => None,
                    Folder::Campaign => Some(campaign?.path.as_path()),
                    Folder::Package(owner) => Some(*roots.get(&owner)?),
                };
                Some((at, root, entry))
            }),
        ));
        index.index_words();
        index.connect(before, None);
        index.files_seen = FilesSeen::around(&stamps_before, &walk_stamps(modules, campaign));
        Ok(index)
    }

    pub(super) fn index_words(&mut self) {
        let items = &self.items;
        self.words = matching::SearchIndex::new(items.len(), |at, add| {
            let item = &items[at];
            if item.searched() {
                add(&item.lower);
                add(&item.lower_body);
            } else if item.note_role() == Some(Role::Session) {
                add(&item.lower);
            }
        });
        #[cfg(not(feature = "test-support"))]
        self.link_words();
        let world = &self.tables.world;
        self.world_words = matching::LiteralIndex::new(world.len(), |doc, add| {
            world_words(&items[world[doc]], add)
        });
        self.world_facets = world
            .iter()
            .map(|&at| world::facets(&items[at].entry))
            .collect();
        self.world_facts = Arc::new(creature_filter::FactIndex::new(
            self.world_facets
                .iter()
                .enumerate()
                .map(|(doc, facets)| (doc as u32, facets)),
        ));
        let mut counts = creature_filter::Counts::default();
        for facets in &self.world_facets {
            counts.add(facets, true);
        }
        self.world_choices = Arc::new(counts.choices());
        self.world_counts = Arc::new(counts);
    }

    /// Everything one note says about another. With `pages`, only those have other mentions
    /// than in `before`.
    fn connect(&mut self, before: Option<&Self>, pages: Option<BTreeSet<usize>>) {
        self.shared_world_names = Arc::new(self.find_shared_world_names());
        self.mention_matcher = Arc::new(MentionMatcher::new(self));
        match (before, pages) {
            (Some(before), Some(pages)) => {
                for at in pages {
                    let old = before
                        .items
                        .get(at)
                        .map(|old| before.sources_named(at, old));
                    let ids = old.into_iter().flatten();
                    let ids = ids.map(|(target, _)| before.items[target].entry.id);
                    self.swap_mentions(at, ids.collect());
                }
            }
            _ => self.mentions = self.all_mentions(),
        }
        self.inside.clear();
        self.members.clear();
        self.groups.clear();
        self.residents.clear();
        self.history.clear();
        let mut world: Vec<usize> = self.tables.world.iter().copied().collect();
        self.sort_positions(&mut world);
        let mut parents = HashMap::new();
        for &at in &world {
            let entry = &self.items[at].entry;
            let id = |at: usize| self.items[at].entry.id;
            if let Some(place) = self.world_target(entry, "in") {
                parents.insert(at, place);
                self.inside.entry(id(place)).or_default().push(at);
            }
            if let Some(home) = self.world_target(entry, "home") {
                self.residents.entry(id(home)).or_default().push(at);
            }
            let groups: Vec<_> = world::part_of(entry)
                .into_iter()
                .map(|value| {
                    let name = world::link_name(value, "Group");
                    (name, self.world_value_target(value))
                })
                .collect();
            for group in groups.iter().filter_map(|&(_, group)| group) {
                if group != at {
                    self.members.entry(id(group)).or_default().push(at);
                }
            }
            if !groups.is_empty() {
                self.groups.insert(entry.id, groups);
            }
        }
        self.relationships = world::related::Relationships::load(self);
        for &at in &world {
            self.read_history(self.items[at].entry.id);
        }
        self.find_place_loops(&parents);
        self.world_checks = Arc::new(world::checks::run(self));
        let mut stories = world::stories::Stories::default();
        for &at in self.world_pages() {
            stories.changed(self, at);
        }
        self.stories = stories;
        self.world_lists = Arc::new(WorldLists::follow(before.map(Self::world_lists), self));
        self.link_problems.take();
        self.note_faults.take();
        if let Some(before) = before {
            before.compare_link_targets(self);
            if before.link_problems.get().is_some() {
                self.link_problem_words(0);
            }
            if before.note_faults.get().is_some() {
                self.note_faults();
            }
        }
    }

    fn find_place_loops(&mut self, parents: &HashMap<usize, usize>) {
        self.place_loop.clear();
        let mut done = HashSet::new();
        for &start in &self.tables.world {
            let (mut path, mut on_path) = (Vec::new(), HashMap::new());
            let mut here = Some(start);
            while let Some(at) = here.filter(|at| !done.contains(at)) {
                if let Some(from) = on_path.insert(at, path.len()) {
                    let notes: Arc<Vec<usize>> = Arc::new(path[from..].to_vec());
                    for (turn, &at) in notes.iter().enumerate() {
                        let id = self.items[at].entry.id;
                        self.place_loop.insert(id, (notes.clone(), turn));
                    }
                    break;
                }
                path.push(at);
                here = parents.get(&at).copied();
            }
            done.extend(path);
        }
    }

    fn read_history(&mut self, id: Uuid) {
        let events = self.find_history(id);
        if events.is_empty() {
            self.history.remove(&id);
        } else {
            self.history.insert(id, events);
        }
    }

    pub fn checked(self: &Arc<Self>) -> Result<Arc<Self>, String> {
        match self.changed_on_disk() {
            Changed::Nothing => Ok(Arc::clone(self)),
            Changed::Notes(files) => self.follow_files(&files).map(Arc::new),
            Changed::Everything => {
                Self::load_after(&self.modules, self.campaign.as_ref(), Some(self)).map(Arc::new)
            }
        }
    }

    pub(crate) fn notes_moved(&self) -> bool {
        self.files_seen
            .changed(&walk_stamps(&self.modules, self.campaign.as_ref()))
            .iter()
            .any(|file| splat::content::is_note_file(file))
    }

    pub(super) fn changed_on_disk(&self) -> Changed {
        let mut changed = Changed::Nothing;
        let now = walk_stamps(&self.modules, self.campaign.as_ref());
        for file in self.files_seen.changed(&now) {
            let own = self.campaign.iter();
            let modules = self.modules.iter();
            let mut roots = own
                .map(|c| (OwnerKey::Campaign(c.id), &c.path))
                .chain(modules.map(|m| (OwnerKey::Package(m.id), &m.path)))
                .filter_map(|(owner, root)| Some((owner, file.strip_prefix(root).ok()?)));
            let (Some((owner, path)), None) = (roots.next(), roots.next()) else {
                return Changed::Everything;
            };
            let Some(path) = path
                .to_str()
                .filter(|_| splat::content::is_note_file(&file))
            else {
                return Changed::Everything;
            };
            let path = path.replace(std::path::MAIN_SEPARATOR, "/");
            changed.add(Changed::file(owner, &path));
        }
        changed
    }

    pub fn followed(&self, paths: &BTreeSet<String>) -> Result<Self, String> {
        let campaign = self.campaign.as_ref().ok_or("No campaign is open.")?;
        let owner = OwnerKey::Campaign(campaign.id);
        self.follow_files(&paths.iter().map(|path| (owner, path.clone())).collect())
    }

    pub(super) fn follow_files(&self, files: &BTreeSet<FileId>) -> Result<Self, String> {
        match self.follow_in_place(files) {
            Some(next) => Ok(next),
            None => Self::load_after(&self.modules, self.campaign.as_ref(), Some(self)),
        }
    }

    /// `None` when the change reaches further than the World notes, so all is read again.
    fn follow_in_place(&self, files: &BTreeSet<FileId>) -> Option<Self> {
        let mut next = Self {
            generation: next_generation(),
            spell_cache: Default::default(),
            loot: Default::default(),
            ..self.clone()
        };
        let (mut gone, mut notes) = (None, Vec::new());
        for (owner, path) in files {
            if let Some(campaign) = &self.campaign
                && *owner == OwnerKey::Campaign(campaign.id)
                && world::is_image(path)
            {
                let file = campaign.path.join(path);
                let images = Arc::make_mut(&mut next.images);
                images.remove(path);
                if file.is_file() {
                    images.add(path, file);
                }
                continue;
            }
            match self.read_changed(*owner, path)? {
                Read::Gone(at) if gone.replace(at).is_none() => {}
                Read::Gone(_) => return None,
                Read::Note(note) => notes.push(note),
            }
        }
        if gone.is_some() && notes.iter().filter(|note| note.at.is_none()).count() != 1 {
            return None;
        }
        let (mut changed, mut moved) = (BTreeSet::new(), Vec::new());
        for note in notes {
            let Note { at, item, .. } = *note;
            if std::path::Path::new(&item.entry.path).is_relative() {
                next.files_seen.0.insert(note.file, note.stamp);
            }
            let old = at.or(gone).map(|at| &self.items[at]);
            if let Some(at) = at
                && same_identity(&self.items[at], &item)
            {
                if item.in_world() {
                    changed.insert(at);
                }
                next.patch(at, item, note.errors);
                continue;
            }
            let builtin = |item: &Item| {
                let rows = self.tables.by_lower.get(&item.lower);
                rows.is_some_and(|rows| rows.iter().any(|&at| self.items[at].is_builtin()))
            };
            let known = self.position(item.entry.id);
            if !item.in_world()
                || builtin(&item)
                || !note.errors.is_empty()
                || known.is_some_and(|known| Some(known) != at.or(gone))
                || (known.is_none() && self.package_owners.contains_key(&item.entry.id))
                || old.is_some_and(|old| {
                    old.source != item.source
                        || old.entry.key != item.entry.key
                        || (old.entry.id != item.entry.id && !old.is_note())
                        || builtin(old)
                })
            {
                return None;
            }
            let at = at.or(gone).unwrap_or(next.items.len());
            if let Some(old) = old {
                next.package_owners.remove(&old.entry.id);
                if let Some(campaign) = &self.campaign {
                    let file = campaign.path.join(&old.entry.path);
                    if old.entry.path != item.entry.path {
                        next.files_seen.0.remove(&file);
                    }
                }
            }
            if !item.is_note() {
                let campaign = self.campaign.as_ref()?.id;
                next.package_owners.insert(item.entry.id, campaign);
                next.usable.as_mut()?.insert(item.entry.id);
            }
            next.put(at, item, note.errors);
            moved.push(at);
        }
        if moved.is_empty() {
            next.change = Some((self.generation, changed.into_iter().collect()));
            return Some(next);
        }
        next.change = None;
        next.link_generation = next.generation;
        let mut order: Vec<usize> = (0..next.items.len()).collect();
        order.sort_by_cached_key(|&at| next.items[at].name_order());
        let mut ranks = vec![0; order.len()];
        for (rank, at) in order.into_iter().enumerate() {
            ranks[at] = rank as u32;
        }
        next.tables = Arc::new(Tables {
            order: Some(ranks),
            ..Tables::of(&next)
        });
        let pages = next.pages_that_name(self, &moved)?;
        next.connect(Some(self), (pages.len() <= 64).then_some(pages));
        Some(next)
    }

    /// The notes whose words can lead to a note that moved, before or after.
    fn pages_that_name(&self, before: &Self, moved: &[usize]) -> Option<BTreeSet<usize>> {
        let mut pages: BTreeSet<usize> = moved.iter().copied().collect();
        for &at in moved {
            for item in before.items.get(at).into_iter().chain([&self.items[at]]) {
                pages.extend(before.mentions_of(item.entry.id));
                let mut names: BTreeSet<String> =
                    links::names_of(&item.entry).into_iter().collect();
                names.extend(
                    world::aliases(&item.entry)
                        .into_iter()
                        .map(str::to_lowercase),
                );
                names.extend([item.lower.clone(), item.entry.id.to_string()]);
                for name in names.iter().filter(|name| !name.is_empty()) {
                    pages.extend(self.link_words().holding_phrase(name));
                    let docs = self.world_words.holding_phrase(name);
                    pages.extend(docs.into_iter().map(|doc| self.tables.world[doc]));
                }
            }
        }
        let resolved = |&at: &usize| {
            let fields = &self.items[at].entry.fields;
            fields.contains_key("splat_requires") || fields.values().any(has_link_mapping)
        };
        (!pages.iter().any(resolved)).then_some(pages)
    }

    fn read_changed(&self, owner: OwnerKey, path: &str) -> Option<Read> {
        let own = matches!(owner, OwnerKey::Campaign(_));
        let root = match owner {
            OwnerKey::Campaign(id) => &self.campaign.as_ref().filter(|c| c.id == id)?.path,
            OwnerKey::Package(id) => &self.modules.iter().find(|m| m.id == id)?.path,
            OwnerKey::Builtin => return None,
        };
        let at = self
            .tables
            .locations
            .get(&(owner, path.to_owned()))
            .copied();
        let old = at.map(|at| &self.items[at]);
        let sessions = self
            .timeline_folder
            .clone()
            .unwrap_or_else(|| root.join(crate::session_notes::DEFAULT_FOLDER));
        let session = old.is_some_and(|old| old.note_role() == Some(Role::Session));
        let external = session && std::path::Path::new(path).is_absolute();
        let (folder, relative) = if external {
            let relative = std::path::Path::new(path).strip_prefix(&sessions).ok()?;
            (&sessions, relative.to_str()?)
        } else {
            (root, path)
        };
        let file = crate::library::note_path(folder, relative).ok()?;
        let folders = self.campaign.iter().map(|c| &c.path);
        let folders = folders
            .chain(self.modules.iter().map(|m| &m.path))
            .chain(external.then_some(&sessions));
        if folders.filter(|f| file.starts_with(f)).nth(1).is_some()
            || (own && !session && file.starts_with(&sessions))
        {
            return None;
        }
        let linked = old.is_none_or(|old| old.in_world() || session);
        if old.is_some_and(|old| old.duplicate_identity)
            || (linked
                && !(self.duplicate_world.is_empty() && self.mention_matcher.shared_ids.is_empty()))
        {
            return None;
        }
        let before = world::Stamp::of(&file);
        if before.is_none()
            && let Some(at) = at
        {
            return (own && old?.in_world()).then_some(Read::Gone(at));
        }
        if old.is_none() {
            let [stem, _] = file_keys(path);
            let files = self.tables.files.get(&stem).into_iter().flatten();
            if !own
                || !splat::content::is_note_file(std::path::Path::new(path))
                || splat::character::campaign_package::in_folder(path)
                || path.split('/').any(|part| part.starts_with('.'))
                || self.broken_world.iter().any(|(broken, _)| broken == path)
                || self.session_names.contains_key(&stem)
                || files
                    .into_iter()
                    .any(|&at| self.items[at].note_role() == Some(Role::Session))
            {
                return None;
            }
        }
        let text = std::fs::read_to_string(&file).ok()?;
        let stamp = before.filter(|before| world::Stamp::of(&file) == Some(*before));
        let (splat_note, problems) = splat::content::file_reading(path, &text);
        if !problems.is_empty()
            || old.is_some_and(|old| splat_note != (old.source == Source::Entry))
        {
            return None;
        }
        let mut errors = Vec::new();
        let item = if splat_note {
            let mut entry = Entry::parse(path, &text).ok()?;
            let kind = old.map_or("world", |old| &old.entry.kind);
            if entry.kind != kind
                || (old.is_none() && entry.key.is_some())
                || entry.fields.contains_key("splat_requires")
                || old.is_some_and(|old| old.entry.fields.contains_key("splat_requires"))
                || entry.fields.values().any(has_link_mapping)
                || at.is_some_and(|at| self.files_with_id(entry.id).iter().any(|&o| o != at))
                || requirements(&entry)?
                    != old.map_or(Some(Vec::new()), |o| requirements(&o.entry))?
            {
                return None;
            }
            splat::content::list_formats::resolve(
                &mut entry,
                &splat::content::formats::Readable::new(std::iter::empty()),
                &text,
            );
            let owner = old.map_or(CAMPAIGN_OWNER, |old| &old.owner).to_owned();
            let mut item = entry_item(entry, owner, own, false, &self.session_names);
            if item.entry.kind == "world" && self.campaign.is_some() {
                let text = own.then_some(text.as_str());
                finish_world_entry(&mut item, text, &self.images, &self.session_names);
            }
            item
        } else {
            let note = world::plain_note(root, &sessions, &file, Some(self), || Some(text))?;
            let role = old.map_or(Some(Role::World), |old| old.note_role());
            if Some(note.role) != role || note.path != path || note.role == Role::Transcript {
                return None;
            }
            errors.extend(property_fault(&note));
            let mut items = note_items(note, &self.images, &self.session_names);
            let item = items.pop()?;
            if heading_items(&item) != old.map_or(Vec::new(), |old| heading_items(old))
                || old.is_some_and(|old| old.source != item.source)
            {
                return None;
            }
            item
        };
        Some(Read::Note(Box::new(Note {
            at,
            item,
            errors,
            file,
            stamp,
        })))
    }

    /// Put the item at its position with its words. The connections follow after.
    fn put(&mut self, at: usize, item: Item, errors: Vec<String>) {
        let item = Arc::new(item);
        if let Some(old) = self.items.get(at) {
            old.spelling(&mut self.spelling, false);
        }
        item.spelling(&mut self.spelling, true);
        if item.is_campaign_file()
            && let Some(words) = self.link_words.get_mut()
        {
            words.replace(at, |add| link_texts(&item, add));
        }
        if item.is_world_note() {
            let prefix = format!("{}: ", item.entry.path);
            self.errors.retain(|error| !error.starts_with(&prefix));
            self.errors.extend(errors);
        }
        if item.in_world() {
            self.words.replace(at, |add| {
                add(&item.lower);
                add(&item.lower_body);
            });
            let doc = self.tables.world.binary_search(&at);
            let doc = doc.unwrap_or(self.world_facets.len());
            self.world_words.replace(doc, |add| world_words(&item, add));
            let facets = world::facets(&item.entry);
            let old = self.world_facets.get(doc).cloned();
            if old.as_ref() != Some(&facets) {
                Arc::make_mut(&mut self.world_facts).apply(doc as u32, old.as_ref(), Some(&facets));
                let counts = Arc::make_mut(&mut self.world_counts);
                if let Some(old) = &old {
                    counts.add(old, false);
                }
                counts.add(&facets, true);
                self.world_choices = Arc::new(counts.choices());
                if doc == self.world_facets.len() {
                    self.world_facets.push_back(facets);
                } else {
                    self.world_facets[doc] = facets;
                }
            }
        }
        if at == self.items.len() {
            self.items.push_back(item);
        } else {
            self.items[at] = item;
        }
    }

    /// A change that no other note's words can depend on.
    fn patch(&mut self, at: usize, item: Item, errors: Vec<String>) {
        let event = world::when(&item.entry).is_some();
        let before = self.sources_named(at, &self.items[at]);
        let mut targets: Vec<usize> = before.into_iter().map(|(target, _)| target).collect();
        let ids = targets.iter().map(|&at| self.items[at].entry.id).collect();
        self.put(at, item, errors);
        let item = self.items[at].clone();
        if let Some(entry) = item.indexed_body() {
            Arc::make_mut(&mut self.bodies).change(at, Some(entry));
            return;
        }
        let outgoing = self.swap_mentions(at, ids);
        targets.extend(&outgoing);
        if item.entry.kind == "world" {
            let mut links = std::mem::take(&mut self.relationships);
            targets.extend(links.replace(self, at, &item));
            self.relationships = links;
        }
        let mut checks = std::mem::take(&mut self.world_checks);
        Arc::make_mut(&mut checks).changed(self, at, &targets, &outgoing);
        self.world_checks = checks;
        if !item.in_world() {
            return;
        }
        let mut stories = std::mem::take(&mut self.stories);
        stories.changed(self, at);
        self.stories = stories;
        for target in targets.into_iter().filter(|_| event) {
            if self.items[target].in_world() {
                self.read_history(self.items[target].entry.id);
            }
        }
        if let Some(mut found) = self.link_problems.take() {
            found.remove(&at);
            found.extend(self.link_problem(at));
            let _ = self.link_problems.set(found);
        }
        if let Some(mut faults) = self.note_faults.take() {
            faults.changed(at, self);
            let _ = self.note_faults.set(faults);
        }
    }

    /// Replace what the page at `at` mentions. `ids` are the notes that it mentioned before.
    fn swap_mentions(&mut self, at: usize, mut ids: Vec<Uuid>) -> Vec<usize> {
        let new = self.sources_named(at, &self.items[at]);
        let outgoing: Vec<usize> = new.iter().map(|(target, _)| *target).collect();
        ids.extend(outgoing.iter().map(|&at| self.items[at].entry.id));
        for id in ids {
            if let Some(list) = self.mentions.get_mut(&id) {
                list.retain(|mention| mention.source != at);
                if list.is_empty() {
                    self.mentions.remove(&id);
                }
            }
        }
        for (target, mentions) in new {
            let id = self.items[target].entry.id;
            let list = self.mentions.entry(id).or_default();
            let place = list.partition_point(|mention| mention.source < at);
            list.splice(place..place, mentions);
        }
        outgoing
    }

    fn sources_named(&self, at: usize, source: &Item) -> Vec<(usize, Vec<Mention>)> {
        let matcher = &self.mention_matcher;
        matcher
            .of_source(
                at,
                source,
                &self.line_destinations(source),
                &mut HashMap::new(),
            )
            .into_iter()
            .map(|(target, mentions)| (matcher.targets[target], mentions))
            .collect()
    }

    pub(super) fn all_mentions(&self) -> imbl::HashMap<Uuid, Vec<Mention>> {
        let mut found: imbl::HashMap<Uuid, Vec<Mention>> = Default::default();
        let mut walked = HashMap::new();
        let matcher = &self.mention_matcher;
        for (at, from) in self.items.iter().enumerate() {
            let lines = self.line_destinations(from);
            for (target, mentions) in matcher.of_source(at, from, &lines, &mut walked) {
                let id = self.items[matcher.targets[target]].entry.id;
                found.entry(id).or_default().extend(mentions);
            }
        }
        found
    }

    fn line_destinations(&self, from: &Item) -> Vec<(usize, usize)> {
        if from.lines.is_empty() {
            return Vec::new();
        }
        let file = NoteFile::of(&from.entry);
        from.lines
            .iter()
            .enumerate()
            .flat_map(|(number, line)| {
                line.resolved_targets(self, &file)
                    .map(move |at| (number, at))
            })
            .collect()
    }

    fn compare_link_targets(&self, next: &mut Self) {
        let mut changed = HashSet::new();
        for (before, after) in [(self, &*next), (&*next, self)] {
            let names = before.tables.link_names.keys();
            changed.extend(
                names
                    .filter(|name| before.named(name).is_empty() != after.named(name).is_empty())
                    .cloned(),
            );
            let keys = before.tables.by_key.keys();
            changed.extend(
                keys.filter(|key| !after.tables.by_key.contains_key(*key))
                    .cloned(),
            );
            let ids = before.tables.by_id.keys();
            changed.extend(
                ids.filter(|id| after.position(**id).is_none())
                    .map(Uuid::to_string),
            );
        }
        if changed.is_empty() {
            next.link_generation = self.link_generation;
            next.changed_links = self.changed_links.clone();
        } else {
            next.changed_links = Some((self.link_generation, Arc::new(changed)));
        }
    }
}
