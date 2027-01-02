//! Builds the content index from the folders, and follows changed files without a full load.
use super::*;
use crate::content_workspace::CampaignDocument;
use crate::library::{FileId, OwnerKey};
use crate::matching::shelf::RoaringBitmap;
use crate::session_notes::FolderChoice;
use splat::content::links::{self, LinkIndex as _};
use splat::content::{Requirements, required_references};

type NameOrder = (Vec<(String, u64)>, String, Uuid);

/// Shared while existing items keep their positions and identities.
#[derive(Clone, Default)]
pub(super) struct Tables {
    /// The relative order of the original positions stays fixed across additions.
    pub order: Arc<[u32]>,
    pub by_name: matching::order::Order,
    pub origins: BTreeMap<Origin, Arc<RoaringBitmap>>,
    pub searched: RoaringBitmap,
    pub private: RoaringBitmap,
    pub creature_set: Arc<RoaringBitmap>,
    pub unused_creatures: Arc<RoaringBitmap>,
    pub linkable: RoaringBitmap,
    pub key_files: imbl::HashMap<String, Vec<usize>>,
    pub id_files: imbl::HashMap<Uuid, Vec<usize>>,
    pub spells: imbl::Vector<usize>,
    pub creatures: imbl::Vector<usize>,
    /// Every name, file name, path and alias, in lower case.
    pub names: imbl::OrdMap<String, Vec<usize>>,
    /// Distinguishing folder or path of each World note with a shared title.
    pub shared_folders: Arc<HashMap<usize, String>>,
    pub world: imbl::Vector<usize>,
    pub world_set: RoaringBitmap,
    /// World notes and items whose saved requirements are literal and resolved here.
    /// Rebuilding the tables without a catalogue drops this evidence.
    literal_requirements: RoaringBitmap,
    /// What a search finds, by section.
    pub sections: HashMap<presentation::Section, Arc<RoaringBitmap>>,
}

impl Tables {
    fn add(&mut self, index: &ContentIndex, at: usize) {
        let items = &index.items;
        let item = &items[at];
        #[cfg(test)]
        TABLE_ROWS.set(TABLE_ROWS.get() + 1);
        let entry = &item.entry;
        match entry.kind.as_str() {
            "spell" => self.spells.push_back(at),
            "creature" => {
                self.creatures.push_back(at);
                Arc::make_mut(&mut self.creature_set).insert(at as u32);
                if !index.usable_in_play(item) {
                    Arc::make_mut(&mut self.unused_creatures).insert(at as u32);
                }
            }
            _ => {}
        }
        Arc::make_mut(self.origins.entry(item.origin).or_default()).insert(at as u32);
        if item.is_private() {
            self.private.insert(at as u32);
        }
        if item.note_role() != Some(Role::Transcript) {
            self.linkable.insert(at as u32);
        }
        if item.searched() {
            self.searched.insert(at as u32);
            Arc::make_mut(self.sections.entry(item.section).or_default()).insert(at as u32);
        }
        if item.in_world() {
            self.world.push_back(at);
            self.world_set.insert(at as u32);
        }
        let add = |files: &mut Vec<usize>| {
            if !files
                .iter()
                .any(|&other| items[other].entry.path == entry.path)
            {
                files.push(at);
            }
        };
        add(self.id_files.entry(entry.id).or_default());
        if let Some(key) = &entry.key {
            add(self.key_files.entry(key.clone()).or_default());
        }
        for name in links::names_of(entry) {
            self.names.entry(name).or_default().push(at);
        }
    }

    pub(super) fn of(index: &ContentIndex, catalogue: Option<&Catalogue>) -> Self {
        let items = &index.items;
        let mut t = Self::default();
        for (at, item) in items.iter().enumerate() {
            t.add(index, at);
            if catalogue.is_some_and(|c| item.literal_requirements(c)) {
                t.literal_requirements.insert(at as u32);
            }
        }
        // An in-place edit keeps the title and path. An incremental addition
        // through add_plain has a new name. All other changes rebuild these tables.
        let mut shared = HashMap::new();
        for (title, named) in t.names.iter() {
            if named.len() < 2 {
                continue;
            }
            let notes = named.iter().copied().filter(|&at| {
                let item = &items[at];
                item.is_private() && item.in_world() && item.lower == *title
            });
            let folders: Vec<_> = notes.clone().map(|at| index.parent_folder(at)).collect();
            if folders.len() >= 2 {
                let ends = PathEnds::new(&folders);
                for (at, folder) in notes.zip(folders) {
                    let clue = ends.own(folder).unwrap_or(&items[at].entry.path);
                    shared.insert(at, clue.to_owned());
                }
            }
        }
        t.shared_folders = Arc::new(shared);
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_cached_key(|&at| items[at].name_order());
        t.by_name = matching::order::Order::of(order.iter().map(|&at| at as u32));
        let mut ranks = vec![0; order.len()];
        for (rank, at) in order.into_iter().enumerate() {
            ranks[at] = rank as u32;
        }
        t.order = ranks.into();
        t
    }
}

impl Item {
    /// A name can become an ID in the catalogue. Check the saved fields before that step.
    fn literal_requirements(&self, catalogue: &Catalogue) -> bool {
        if !self.is_private()
            || self.is_note()
            || !matches!(self.entry.kind.as_str(), "world" | "item")
            || !self.entry.flags.is_empty()
            || !self.entry.fields.contains_key("splat_requires")
        {
            return false;
        }
        let folder = catalogue.campaign_files.as_ref();
        let Some(saved) = folder.and_then(|folder| folder.note(&self.entry.path)) else {
            return false;
        };
        !saved.fields.values().any(has_link_mapping)
            && requirements(saved).is_some_and(|needs| {
                !needs.is_empty() && needs.iter().all(|need| catalogue.resolves_once(need))
            })
    }

    pub(super) fn name_order(&self) -> NameOrder {
        (
            crate::library::natural_key(&self.lower),
            self.lower.clone(),
            self.entry.id,
        )
    }

    fn spelling(&self, words: &mut crate::spelling::Vocabulary, add: bool) {
        if !self.is_builtin()
            && (!self.is_private()
                || self.in_world()
                || matches!(self.entry.kind.as_str(), "creature" | "character"))
        {
            words.change(&self.entry, !self.is_private(), add);
        }
        // The DM knows a name that a note links, also before that name has a note.
        for name in self.lines.iter().flat_map(|line| &line.links) {
            words.take(name.rsplit('/').next().unwrap_or(name), add);
        }
    }

    /// Other notes can name it, so its page lists them.
    pub(crate) fn has_mentions(&self) -> bool {
        self.in_world() || self.note_role() == Some(Role::Session)
    }

    fn indexed_body(&self) -> Option<&Entry> {
        (!self.is_note() && !self.in_world()).then_some(&self.entry)
    }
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

/// Links and mentions still lead to the same note, in the same place and groups.
fn same_identity(a: &Item, b: &Item) -> bool {
    let fields = |item: &Item, key: &str| {
        let world = item.entry.fields.get("splat_world");
        world.and_then(|world| world.get(key)).cloned()
    };
    let (x, y) = (&a.entry, &b.entry);
    (x.id, &x.name, &x.path, &x.key) == (y.id, &y.name, &y.path, &y.key)
        && links::copy_origin(x) == links::copy_origin(y)
        && world::aliases(x) == world::aliases(y)
        && world::link_values(x, "part_of") == world::link_values(y, "part_of")
        && ["in", "home"]
            .iter()
            .all(|key| fields(a, key) == fields(b, key))
        && a.section.label() == b.section.label()
        && a.origin == b.origin
        && a.is_private() == b.is_private()
        && a.note_role() == b.note_role()
        && (x.kind == "creature") == (y.kind == "creature")
}

pub(super) fn roots<'a>(
    modules: &'a [Module],
    campaign: Option<&'a Campaign>,
) -> impl Iterator<Item = &'a PathBuf> {
    campaign
        .map(|c| &c.path)
        .into_iter()
        .chain(modules.iter().map(|m| &m.path))
}

fn walk_stamps(modules: &[Module], campaign: Option<&Campaign>) -> HashMap<PathBuf, world::Stamp> {
    let mut stamps = HashMap::new();
    for root in roots(modules, campaign) {
        world::stamps(root, &mut stamps);
    }
    stamps
}

/// The typed World file that Lookup read and the versions on either side of the edit.
pub struct WorldEdit {
    file: EntryFile,
    before: u64,
    after: u64,
}

impl WorldEdit {
    pub fn file(&self) -> &EntryFile {
        &self.file
    }

    pub fn matches(&self, before: &str, after: &str) -> bool {
        text_hash(before) == self.before && text_hash(after) == self.after
    }
}

/// The one campaign World file a complete set of watches found.
pub(super) struct WatchedNote {
    since: u64,
    at: usize,
}

impl WatchedNote {
    fn healthy(index: &ContentIndex, at: usize) -> Option<&Item> {
        let item = index.items.get(at)?;
        (item.is_private()
            && item.in_world()
            && item.duplicate_identity.is_none()
            && item.property_fault().is_none()
            && index.files_with_id(item.entry.id) == [at])
        .then_some(item)
    }

    fn single(index: &ContentIndex, changed: &Changed) -> Option<Self> {
        let Changed::Notes(files) = changed else {
            return None;
        };
        if files.len() != 1 {
            return None;
        }
        let (OwnerKey::Campaign(id), path) = files.first()? else {
            return None;
        };
        let at = index.campaign_file(*id, path)?;
        Self::healthy(index, at)?;
        Some(Self {
            since: index.generation,
            at,
        })
    }

    pub(super) fn accepted(
        &self,
        before: &ContentIndex,
        next: &ContentIndex,
    ) -> Option<ReaderCheck> {
        // A save can overtake the check. A full read can include other changes.
        // A change of type or date can reorder World while keeping this file in place.
        if before.generation != self.since || next.last_full_read != before.last_full_read {
            return None;
        }
        let old = &before.items[self.at];
        let new = Self::healthy(next, self.at)?;
        if !same_identity(old, new) || !world::same_roster_fields(&old.entry, &new.entry) {
            return None;
        }
        if new.is_world_note() {
            return Some(ReaderCheck::None);
        }
        Some(ReaderCheck::Updated(WorldEdit {
            file: next.entry_file(self.at)?,
            before: old.source_text()?,
            after: new.source_text()?,
        }))
    }
}

#[cfg(test)]
thread_local! {
    /// What another program does during the next reading, after its look for the session folder.
    pub(super) static WHILE_READING: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

impl ContentIndex {
    pub(crate) fn belongs_to(&self, campaign: &Campaign) -> bool {
        self.campaign.as_ref().map(Campaign::place) == Some(campaign.place())
    }

    pub fn load(modules: &[Module], campaign: Option<&Campaign>) -> Result<Self, String> {
        Self::load_after(modules, campaign, None)
    }

    pub(super) fn load_after(
        modules: &[Module],
        campaign: Option<&Campaign>,
        before: Option<&Self>,
    ) -> Result<Self, String> {
        // The session folder can come during a long reading, after its look for the folder. A rename
        // must not miss the links in there, so read once more.
        match Self::read(modules, campaign, before)? {
            index if index.session_folder_came() => Self::read(modules, campaign, before),
            index => Ok(index),
        }
    }

    fn read(
        modules: &[Module],
        campaign: Option<&Campaign>,
        before: Option<&Self>,
    ) -> Result<Self, String> {
        // A folder that cannot be read is a fault of the canvas page.
        let canvases = campaign.and_then(|campaign| world::canvas::list(&campaign.path).ok());
        let canvases = canvases.unwrap_or_default();
        // A file that changes during the load has another stamp later, so it is followed.
        let stamps = walk_stamps(modules, campaign);
        let catalogue = Catalogue::load(modules, campaign)?;
        let files = campaign.zip(catalogue.campaign_files.as_ref());
        let read = files.map(|(campaign, folder)| CampaignDocument::read_in(campaign, folder));
        let prior = before.filter(|index| campaign.is_some_and(|c| index.belongs_to(c)));
        let template_folder = read
            .as_ref()
            .map(|doc| FolderChoice::for_templates(doc, prior.map(|i| &i.template_folder)))
            .unwrap_or_default();
        let manifest = read.map(|result| result.map_err(|why| why.message().to_owned()));
        let document = manifest.as_ref().and_then(|result| result.as_ref().ok());
        let own = || catalogue.entries.values().filter(|entry| entry.private);
        let usable = campaign.map(|campaign| {
            let mut usable: imbl::HashSet<_> = own().map(|entry| entry.entry.id).collect();
            if let Some(document) = document {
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
        let timeline_folder = document.and_then(|doc| template_folder.current(&doc.campaign).ok());
        #[cfg(test)]
        if let Some(act) = WHILE_READING.take() {
            act();
        }
        let sessions_folder = timeline_folder.clone().or_else(|| {
            campaign.map(|campaign| campaign.path.join(crate::session_notes::DEFAULT_FOLDER))
        });
        let other_campaigns = files
            .map(|(_, folder)| folder.other_campaigns.clone())
            .unwrap_or_default();
        let scan = campaign
            .zip(sessions_folder.as_deref())
            .map(|(campaign, sessions)| {
                world::scan_after(campaign, sessions, &other_campaigns, before)
            });
        let session_names = session_names(
            campaign,
            sessions_folder.as_deref(),
            scan.iter()
                .flat_map(|scan| scan.notes.iter().map(|note| note.path.as_str()))
                .chain(own().map(|entry| entry.entry.path.as_str())),
        );
        let claimed = campaign
            .map(|campaign| catalogue.world_claims(campaign))
            .unwrap_or_default();
        let mut duplicate_world = BTreeMap::new();
        for item in catalogue.duplicate_world() {
            if let Some(group) = claimed.get(&item.entry.id) {
                duplicate_world.insert(item.entry.path.clone(), group.clone());
            }
        }
        let copies: HashMap<_, _> = claimed
            .values()
            .flat_map(|group| group.iter())
            .filter(|copy| copy.campaign_file())
            .map(|copy| (copy.path(), copy))
            .collect();
        let mut items: Vec<Item> = catalogue
            .entries
            .values()
            .chain(catalogue.duplicate_world())
            .filter(|e| is_content(&e.entry))
            .map(|e| {
                let duplicate = copies
                    .get(e.entry.path.as_str())
                    .copied()
                    .filter(|_| e.private);
                let entry = match duplicate {
                    Some(_) => copy_for_lookup(&catalogue, &e.entry),
                    None => e.entry.clone(),
                };
                let (owner, folder) = if e.private {
                    (CAMPAIGN_OWNER.to_owned(), Folder::Campaign)
                } else if Some(e.owner) == builtin {
                    (catalogue.package_label(e.owner), Folder::Builtin)
                } else {
                    (catalogue.package_label(e.owner), Folder::Package(e.owner))
                };
                entry_item(entry, owner, folder, duplicate, &session_names)
            })
            .collect();
        let mut errors = catalogue.errors.clone();
        let mut images = world::Images::default();
        let mut broken_world = Vec::new();
        if let Some(folder) = &catalogue.campaign_files
            && let Some(scan) = scan
        {
            broken_world.extend(
                folder
                    .errors
                    .iter()
                    .map(|error| (error.path.clone(), error.message.clone())),
            );
            for item in &mut items {
                let text = folder.text(&item.entry.path);
                let text = text.filter(|_| item.is_private());
                if item.entry.kind == "world" {
                    finish_world_entry(item, text, &scan.images, &session_names);
                } else {
                    item.source_text = text.map(text_hash);
                }
            }
            let notes = scan.notes.into_iter();
            items.extend(notes.map(|note| note_item(note, &scan.images, &session_names)));
            errors.extend(items.iter().filter_map(Item::property_fault));
            images = scan.images;
        }
        errors.sort();
        items.sort_by_cached_key(Item::name_order);
        // World notes have their own folder index. For catalogue entries a
        // name, path or kind change always requires a fresh catalogue.
        let entries = items.iter().enumerate().filter_map(|(at, item)| {
            let entry = item.indexed_body()?;
            Some((at, (entry.kind.as_str(), item.lower.as_str()), entry.id))
        });
        for (at, file) in crate::library::entry_files(&catalogue, entries) {
            items[at].file_clue = Some(file);
        }
        for group in items.chunk_by_mut(|a, b| a.lower == b.lower) {
            let shared = group
                .iter()
                .any(|item| !item.is_builtin() && item.searched());
            group.iter_mut().for_each(|item| item.name_shared = shared);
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
        let generation = next_made();
        let mut index = Self {
            campaign: campaign.cloned(),
            other_campaigns,
            manifest: manifest.map(|result| result.map(|doc| doc.path)),
            timeline_folder,
            template_folder,
            modules: modules.to_vec(),
            items: items.into_iter().map(Arc::new).collect(),
            usable,
            duplicate_world: Arc::new(duplicate_world),
            duplicate_world_ids: Arc::new(claimed),
            repair_users: Arc::clone(&catalogue.repair_users),
            errors: errors.into(),
            generation,
            last_full_read: generation,
            catalogue: Some(Arc::clone(catalogue.source_key())),
            link_generation: generation,
            images: Arc::new(images),
            canvases: Arc::new(Canvases::new(canvases)),
            spelling,
            broken_paths: Arc::new(BrokenPaths::new(&broken_world)),
            broken_world: Arc::new(broken_world),
            session_names: Arc::new(session_names),
            ..Default::default()
        };
        index.template_hints = index.read_templates();
        index.tables = Arc::new(Tables::of(&index, Some(&catalogue)));
        let roots: HashMap<_, _> = modules.iter().map(|m| (m.id, m.path.as_path())).collect();
        index.bodies = Arc::new(crate::body_search::Bodies::new(
            index.items.iter().enumerate().filter_map(|(at, item)| {
                let entry = item.indexed_body()?;
                let root = match index.items[at].folder {
                    Folder::Builtin => None,
                    Folder::Campaign => Some(campaign?.path.as_path()),
                    Folder::Package(owner) => Some(*roots.get(&owner)?),
                };
                Some((at, root, entry))
            }),
        ));
        index.index_words();
        index.connect(before, None);
        index.files_seen = stamps.into_iter().collect();
        Ok(index)
    }

    pub(super) fn index_words(&mut self) {
        let items = &self.items;
        self.name_words = matching::Labels::new(items.iter().map(|item| name_words(item)));
        self.locations = Arc::new(
            (0..items.len())
                .filter(|&at| self.items[at].location().is_some())
                .map(number)
                .collect(),
        );
        self.facets = items.iter().map(|item| facets_of(item)).collect();
        let facets = &self.facets;
        let known = facets.iter().enumerate();
        self.shelf = Shelf {
            lines: matching::SearchIndex::for_lines(items.len(), |at, add| {
                shelf_words(&items[at], facets[at].as_ref(), add);
            }),
            facts: creature_filter::FactIndex::new(
                known.filter_map(|(at, facets)| Some((at as u32, facets.as_ref()?))),
            ),
        };
        self.headings = Default::default();
        self.world_order = Default::default();
        self.field_uses = Default::default();
        for (at, item) in items.iter().enumerate() {
            self.headings.replace(at, None, item);
            self.world_order.replace(at, None, item);
            self.field_uses.replace(None, item);
        }
        self.texts = matching::BodyIndex::new(items.len(), |at, add| {
            text_words(&items[at], add);
        });
        #[cfg(not(feature = "test-support"))]
        self.link_words();
        let world = self
            .tables
            .world
            .iter()
            .filter_map(|&at| facets[at].as_ref());
        self.world_choices = Arc::new(creature_filter::choices(world));
    }

    /// Everything one note says about another. After a move, only the words of `pages` can
    /// lead to another note than in the index `before`.
    fn connect(&mut self, before: Option<&Self>, pages: Option<&BTreeSet<usize>>) {
        self.mention_matcher = Arc::new(MentionMatcher::new(self));
        let kept = before.zip(pages);
        if let Some((before, pages)) = kept {
            for &at in pages {
                let old = before.items.get(at);
                let old = old
                    .map(|old| before.sources_named(at, old))
                    .unwrap_or_default();
                let ids = old.keys().map(|&target| before.items[target].entry.id);
                self.swap_mentions(at, ids.collect());
            }
        } else {
            self.mentions.clear();
            for at in 0..self.items.len() {
                self.swap_mentions(at, Vec::new());
            }
        }
        self.members.clear();
        self.groups.clear();
        self.residents.clear();

        let mut world: Vec<usize> = self.tables.world.iter().copied().collect();
        self.sort_positions(&mut world);
        let mut parents = HashMap::new();
        let mut inside = HashMap::<_, Vec<_>>::new();
        for &at in &world {
            let entry = &self.items[at].entry;
            let id = |at: usize| self.items[at].entry.id;
            if let Some(place) = self.world_target(entry, "in") {
                parents.insert(at, place);
                inside.entry(id(place)).or_default().push(at);
            }
            if let Some(home) = self.world_target(entry, "home") {
                self.residents.entry(id(home)).or_default().push(at);
            }
            let groups: Vec<_> = world::link_values(entry, "part_of")
                .iter()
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
        self.parents = Arc::new(places::Parents::new(parents, inside));
        self.relationships = world::related::Relationships::load(self);
        let checks = kept.map(|(before, pages)| (&*before.world_checks, pages));
        self.world_checks = Arc::new(world::checks::run(self, checks));
        let mut stories = world::stories::Stories::default();
        for &at in self.world_pages() {
            stories.changed(self, at);
        }
        self.stories = stories;
        let lists = before.map(|before| before.world_lists.clone());
        self.world_lists = Arc::new(WorldLists::follow(&lists.unwrap_or_default(), self));
        self.note_faults.take();
        if let Some(before) = before {
            before.compare_link_targets(self);
            if before.note_faults.get().is_some() {
                self.note_faults();
            }
        }
    }

    pub fn checked(self: &Arc<Self>) -> Result<Arc<Self>, String> {
        // A check before a write or Undo is independent of the window's watcher.
        match self.changed_on_disk(None).0 {
            Changed::Nothing => Ok(Arc::clone(self)),
            Changed::Notes(files) => self.follow_files(&files).map(Arc::new),
            Changed::Everything => {
                Self::load_after(&self.modules, self.campaign.as_ref(), Some(self)).map(Arc::new)
            }
        }
    }

    /// The index as it is once this file is at `path` with this name: where a link leads then.
    pub(crate) fn after_move(&self, at: usize, path: &str, name: &str) -> Self {
        let mut item = Item::clone(&self.items[at]);
        if item.entry.id == world::note_id(&item.entry.path) {
            item.entry.id = world::note_id(path);
        }
        path.clone_into(&mut item.entry.path);
        name.clone_into(&mut item.entry.name);
        item.lower = name.to_lowercase();
        let mut next = self.clone();
        next.world_order.replace(at, Some(&self.items[at]), &item);
        next.items[at] = Arc::new(item);
        next.loot = Default::default();
        next.tables = Arc::new(Tables::of(&next, None));
        next
    }

    fn read_templates(&self) -> crate::note_template::Hints {
        let Some(campaign) = &self.campaign else {
            return Default::default();
        };
        let folder = match self.template_folder.current(campaign) {
            Ok(folder) => folder,
            Err(why) => return crate::note_template::Hints::failed(why.into()),
        };
        let files = crate::note_template::stored(&folder, Some(campaign));
        crate::note_template::hints(
            &campaign.path,
            &folder,
            files.as_ref().map(|files| {
                files
                    .iter()
                    .map(|file| (file.path.as_path(), file.body.as_deref()))
            }),
        )
    }

    /// The index can have seen a refusal between two identical Session scans.
    /// After a folder move, a scan of the old folder cannot update this index.
    pub fn templates_changed<'a>(
        &self,
        campaign: &Campaign,
        folder: &std::path::Path,
        files: Result<
            impl Iterator<Item = (&'a std::path::Path, Result<&'a str, &'a String>)>,
            &'a String,
        >,
    ) -> bool {
        self.belongs_to(campaign)
            && self.template_folder.current(campaign).as_deref() == Ok(folder)
            && self.template_hints != crate::note_template::hints(&campaign.path, folder, files)
    }

    fn moved_files(&self, mut watches: Option<&mut watch::Watches>) -> (Vec<PathBuf>, bool) {
        let mut moved = Vec::new();
        let mut watched = true;
        for root in roots(&self.modules, self.campaign.as_ref()) {
            if let Some(paths) = watches.as_mut().and_then(|watch| watch.paths(root)) {
                for path in paths.into_iter().filter(|path| world::tracked(path)) {
                    let now = if path.is_symlink() {
                        None
                    } else {
                        world::Stamp::at(&path)
                    };
                    if self.files_seen.get(&path) != now.as_ref() {
                        moved.push(path);
                    }
                }
                continue;
            }
            watched = false;
            let mut now = HashMap::new();
            world::stamps(root, &mut now);
            // A folder without a watch need not visit another folder's entries.
            let seen = self.files_seen.range(root.clone()..);
            for (path, stamp) in seen.take_while(|(path, _)| path.starts_with(root)) {
                if now.remove(path).as_ref() != Some(stamp) {
                    moved.push(path.clone());
                }
            }
            moved.extend(now.into_keys());
        }
        (moved, watched)
    }

    /// A drive or a sync can bring the session folder after the reading that looked for it. Only a
    /// campaign with readable settings has one, so a full reading always ends this.
    fn session_folder_came(&self) -> bool {
        let is_there = |campaign| self.template_folder.current(campaign).is_ok();
        self.timeline_folder.is_none()
            && matches!(self.manifest, Some(Ok(_)))
            && self.campaign.as_ref().is_some_and(is_there)
    }

    pub(super) fn changed_on_disk(
        &self,
        watches: Option<&mut watch::Watches>,
    ) -> (Changed, Option<WatchedNote>) {
        let mut changed = Changed::Nothing;
        let (moved, watched) = self.moved_files(watches);
        for file in moved {
            let own = self.campaign.iter();
            let modules = self.modules.iter();
            let mut roots = own
                .map(|c| (OwnerKey::Campaign(c.id), &c.path))
                .chain(modules.map(|m| (OwnerKey::Package(m.id), &m.path)))
                .filter_map(|(owner, root)| Some((owner, file.strip_prefix(root).ok()?)));
            let (Some((owner, path)), None) = (roots.next(), roots.next()) else {
                return (Changed::Everything, None);
            };
            let Some(path) = path
                .to_str()
                .filter(|_| splat::content::is_note_file(&file))
            else {
                return (Changed::Everything, None);
            };
            let path = path.replace(std::path::MAIN_SEPARATOR, "/");
            changed.add(Changed::file(owner, &path));
        }
        if self.session_folder_came() {
            return (Changed::Everything, None);
        }
        if let Some(campaign) = &self.campaign {
            // The session folder may be outside the folders in moved_files.
            if self.read_templates() != self.template_hints {
                changed.add(Changed::templates(campaign.id));
            }
            if world::canvas::list(&campaign.path).is_ok_and(|now| now != self.canvases.names) {
                changed.add(Changed::canvases(campaign.id));
            }
        }
        let note = if watched {
            WatchedNote::single(self, &changed)
        } else {
            None
        };
        (changed, note)
    }

    pub fn followed(&self, paths: &BTreeSet<String>) -> Result<Self, String> {
        let campaign = self.campaign.as_ref().ok_or("No campaign is open.")?;
        let owner = OwnerKey::Campaign(campaign.id);
        self.follow_files(&paths.iter().map(|path| (owner, path.clone())).collect())
    }

    pub(super) fn follow_files(&self, files: &BTreeSet<FileId>) -> Result<Self, String> {
        // The session folder can come while the files are read.
        match self.follow_in_place(files) {
            Some(next) if !next.session_folder_came() => Ok(next),
            _ => Self::load_after(&self.modules, self.campaign.as_ref(), Some(self)),
        }
    }

    /// `None` when the change reaches further than the World notes, so all is read again.
    fn follow_in_place(&self, files: &BTreeSet<FileId>) -> Option<Self> {
        let mut next = Self {
            generation: next_made(),
            spell_cache: Default::default(),
            ..self.clone()
        };
        let (mut gone, mut notes) = (None, Vec::new());
        let mut canvases = false;
        let mut external = crate::session_notes::CampaignFolders::new(
            self.campaign
                .as_ref()
                .zip(self.timeline_folder.as_deref())
                .map(|(c, folder)| c.files_in(folder)),
        );
        for (owner, path) in files {
            // Only a fresh reading can tell if this folder still belongs to another campaign.
            if matches!(owner, OwnerKey::Campaign(_))
                && (self.other_campaigns.contains(path)
                    || (std::path::Path::new(path).is_absolute()
                        && external.check_note(path.as_ref()).is_err()))
            {
                return None;
            }
            if let Some(campaign) = &self.campaign
                && *owner == OwnerKey::Campaign(campaign.id)
                && path == crate::session_notes::TEMPLATES
            {
                next.template_hints = self.read_templates();
                if self.template_hints.catalogue != next.template_hints.catalogue {
                    return None;
                }
                continue;
            }
            if let Some(campaign) = &self.campaign
                && *owner == OwnerKey::Campaign(campaign.id)
                && path == world::canvas::FOLDER
            {
                if let Ok(names) = world::canvas::list(&campaign.path) {
                    next.canvases = Arc::new(Canvases::new(names));
                    canvases = true;
                }
                continue;
            }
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
            match self.read_changed(*owner, path, &mut next.files_seen)? {
                (at, Some(item)) => notes.push((at, item)),
                (at, None) if gone.is_none() => gone = at,
                _ => return None,
            }
        }
        if gone.is_some() && notes.iter().filter(|(at, _)| at.is_none()).count() != 1 {
            return None;
        }
        let kept = |at: Option<usize>, item: &Item| {
            at.is_some_and(|at| same_identity(&self.items[at], item))
        };
        // One note that moves can change what every other read note leads to.
        let in_place = notes.iter().all(|(at, item)| kept(*at, item));
        let (mut read, mut moved) = (BTreeSet::new(), Vec::new());
        let mut regroup = false;
        for (at, item) in notes {
            let kept = kept(at, &item);
            if item.entry.fields.contains_key("splat_requires") && (!kept || files.len() != 1) {
                return None;
            }
            // An edit to one other World note can reuse the choice of copies only
            // while the same files own the same names and IDs.
            if !self.duplicate_world.is_empty() && at.is_none_or(|at| self.items[at].has_mentions())
            {
                let at = at?;
                let healthy = |note: &Item| {
                    note.is_private()
                        && note.in_world()
                        && note.entry.flags.is_empty()
                        && note.property_fault().is_none()
                        && !note.entry.fields.contains_key("splat_requires")
                };
                if files.len() != 1
                    || !kept
                    || self.files_with_id(item.entry.id) != [at]
                    || !healthy(&self.items[at])
                    || !healthy(&item)
                {
                    return None;
                }
            }
            let old = at.or(gone).map(|at| &self.items[at]);
            let builtin = |item: &Item| {
                let mut same = self.titled(&item.lower);
                same.any(|at| self.items[at].is_builtin())
            };
            // Make NPC note links one new note to a creature already in this campaign.
            // The creature already shares the NPC's name with any built-in namesake.
            let library_npc = if at.is_none() && !item.is_note() {
                match requirements(&item.entry)?.as_slice() {
                    [] => false,
                    [Reference::Id(id)]
                        if files.len() == 1 && self.library_npc(&item.entry, *id) =>
                    {
                        true
                    }
                    _ => return None,
                }
            } else {
                false
            };
            if !kept
                && (!item.in_world()
                    || (!library_npc && builtin(&item))
                    || item.property_fault().is_some()
                    || old.is_some_and(|old| {
                        old.note != item.note
                            || old.entry.key != item.entry.key
                            || (old.entry.id != item.entry.id && !old.is_note())
                            || builtin(old)
                    }))
            {
                return None;
            }
            let at = at.or(gone).unwrap_or(next.items.len());
            read.insert(at);
            if in_place {
                let old = &self.items[at].entry;
                let kind = world::world_type(old);
                let retyped = kind != world::world_type(&item.entry);
                let reordered = retyped || world::when(old) != world::when(&item.entry);
                regroup |= reordered;
                next.patch(at, item, reordered);
                if retyped {
                    let mut lists = std::mem::take(&mut next.world_lists);
                    Arc::make_mut(&mut lists).retype(&next, at, kind);
                    next.world_lists = lists;
                }
                continue;
            }
            if !kept {
                moved.push(at);
                if item.is_private() && !item.is_note() {
                    next.usable.as_mut()?.insert(item.entry.id);
                }
            }
            next.put(at, item);
        }
        // A new name or alias can change the link that selects an item.
        if in_place && !canvases {
            next.follow_loot(self, read.iter().copied());
        } else {
            next.loot = Default::default();
        }
        if in_place {
            read.retain(|&at| next.items[at].in_world());
            next.change = (!regroup).then(|| {
                (
                    self.generation,
                    WorldChange::Replaced(read.into_iter().collect()),
                )
            });
            if canvases {
                // Each link to the canvas has another look now.
                (next.change, next.link_generation) = (None, next.generation);
            }
            return Some(next);
        }
        // Changed names or links affect the other catalogue readers.
        // A unique plain note can narrow this to an addition in add_plain.
        let change = next.typed_files(self, gone, &read, files.len());
        next.change = Some((self.generation, WorldChange::Catalogue(change)));
        next.link_generation = next.generation;
        if files.len() == 1
            && let [at] = moved[..]
            && at == self.items.len()
            && let Some(names) = self.new_plain_names(&next.items[at])
        {
            return next.add_plain(self, at, names);
        }
        next.tables = Arc::new(Tables::of(&next, None));
        // A second file with an id is a choice for the DM, which a load prepares.
        let alone = |&at: &usize| next.files_with_id(next.items[at].entry.id) == [at];
        if !moved.iter().all(alone) {
            return None;
        }
        let mut pages = next.pages_that_name(self, &moved)?;
        pages.extend(read);
        next.connect(Some(self), Some(&pages));
        Some(next)
    }

    /// Only the typed notes of this campaign have the same text in every
    /// catalogue. Account for the old path and every rewritten link too.
    fn typed_files(
        &self,
        before: &Self,
        gone: Option<usize>,
        read: &BTreeSet<usize>,
        count: usize,
    ) -> Option<CatalogueChange> {
        if read.len() + usize::from(gone.is_some()) != count {
            return None;
        }
        let mut files = Vec::with_capacity(count);
        if let Some(at) = gone {
            files.push((before.items[at].entry.path.clone(), None));
        }
        for &at in read {
            let item = &self.items[at];
            if !item.is_private() || item.is_note() {
                return None;
            }
            files.push((item.entry.path.clone(), Some(item.source_text()?)));
        }
        Some(CatalogueChange::World {
            from: self.catalogue.clone()?,
            files: files.into(),
        })
    }

    /// The same links still reach the same items. One private file can supply
    /// both an item and roll tables. A cold cache stays private to its snapshot.
    fn follow_loot(&mut self, before: &Self, read: impl IntoIterator<Item = usize>) {
        self.loot = before.loot.clone();
        for at in read {
            let item = &self.items[at];
            let previous = before.items.get(at);
            let old = previous.map_or("", |old| old.entry.body.as_ref());
            let new = item.entry.body.as_ref();
            let marked = |body: &str| body.contains(splat::content::ROLLS_MARKER);
            let tables = item.is_private() && old != new && (marked(old) || marked(new));
            let choice = item.entry.kind == "item";
            if !choice && !tables {
                continue;
            }
            let Some(sources) = self.loot.get() else {
                self.loot = Default::default();
                return;
            };
            let mut sources = (**sources).clone();
            let mut changed = false;
            if choice {
                let replacement = previous
                    .filter(|old| {
                        item.is_private()
                            && old.entry.flags.is_empty()
                            && item.entry.flags.is_empty()
                            && crate::library::same_item_except_rarity(&old.entry, &item.entry)
                    })
                    .and_then(|_| self.loot_item(at))
                    .and_then(|new| sources.replace_item(new));
                let Some(replaced) = replacement else {
                    self.loot = Default::default();
                    return;
                };
                changed = replaced;
            }
            let changed_tables = tables && sources.tables.replace(&item.entry.path, old, new);
            if changed || changed_tables {
                self.loot = Arc::new(std::sync::OnceLock::from(Arc::new(sources)));
            }
        }
    }

    /// A new plain file adds no typed name to the mention matcher. If one of its
    /// names already leads somewhere, the old target may need a different link.
    fn new_plain_names(&self, item: &Item) -> Option<HashSet<String>> {
        if !item.is_world_note() || !item.is_private() || item.properties.is_some() {
            return None;
        }
        let entry = &item.entry;
        let mut names = links::names_of(entry);
        names.push(entry.id.to_string());
        let taken = |name: &String| {
            self.tables.names.contains_key(name)
                || self.tables.key_files.contains_key(name)
                || Uuid::parse_str(name).is_ok_and(|id| self.tables.id_files.contains_key(&id))
        };
        (!names.iter().any(taken)).then(|| names.into_iter().collect())
    }

    /// Keep every previous position. Only a source that can name this file
    /// can gain a target or lose a missing-link warning.
    fn add_plain(mut self, before: &Self, at: usize, names: HashSet<String>) -> Option<Self> {
        let mut tables = (*before.tables).clone();
        tables.add(&self, at);
        let key = self.items[at].name_order();
        let rank = tables
            .by_name
            .rank(|old| self.items[old as usize].name_order().cmp(&key));
        tables.by_name.insert_next(number(at), rank);
        self.tables = Arc::new(tables);

        let pages = self.pages_that_name(before, &[at])?;
        // The place tree, residents and group membership need a structural update.
        let placed = |&page: &usize| {
            let entry = &self.items[page].entry;
            ["in", "home"]
                .iter()
                .any(|key| self.world_target(entry, key) == Some(at))
                || world::link_values(entry, "part_of")
                    .iter()
                    .any(|v| self.world_value_target(v) == Some(at))
        };
        if pages.iter().any(placed) {
            self.connect(Some(before), Some(&pages));
            return Some(self);
        }
        let sources = pages
            .iter()
            .copied()
            .filter(|&page| page != at && self.items[page].in_world())
            .collect();
        self.change = Some((before.generation, WorldChange::Added { at, sources }));
        self.changed_links = Some((before.link_generation, Arc::new(names)));
        self.follow_loot(before, [at]);
        for page in pages {
            let old = before
                .items
                .get(page)
                .map(|item| before.sources_named(page, item))
                .unwrap_or_default();
            self.reconnect(page, old, page == at);
        }
        Some(self)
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
                    let named = self.shelf.lines.holding_phrase(name).into_iter();
                    let named = named.chain(self.texts.holding_phrase(name));
                    pages.extend(named.filter(|&at| self.items[at].in_world()));
                }
            }
        }
        let resolved = |&at: &usize| {
            let fields = &self.items[at].entry.fields;
            fields.contains_key("splat_requires") || fields.values().any(has_link_mapping)
        };
        (!pages.iter().any(resolved)).then_some(pages)
    }

    fn library_npc(&self, entry: &Entry, id: Uuid) -> bool {
        let [at] = self.files_with_id(id) else {
            return false;
        };
        let source = &self.items[*at];
        source.is_private()
            && source.entry.name == entry.name
            && world::world_type(entry) == world::WorldType::NPC
            && self.world_target(entry, "creature") == Some(*at)
    }

    /// The tables keep the identity of each target. A later edit can have left it with a fault.
    fn still_available(&self, at: usize, new: &Entry, needs: &[Reference]) -> bool {
        let ready = |need: &Reference| {
            self.position_of(need).is_some_and(|at| {
                let target = &self.items[at];
                self.files_with_id(target.entry.id) == [at]
                    && !target.is_note()
                    && target.entry.flags.is_empty()
                    && self.usable_in_play(target)
            })
        };
        let old = &self.items[at];
        self.tables.literal_requirements.contains(at as u32)
            && (old.in_world() || crate::library::same_item_except_rarity(&old.entry, new))
            && needs.iter().all(ready)
    }

    /// The place of a changed file, and its new item. A file that is gone has none.
    fn read_changed(
        &self,
        owner: OwnerKey,
        path: &str,
        seen: &mut imbl::OrdMap<PathBuf, world::Stamp>,
    ) -> Option<(Option<usize>, Option<Item>)> {
        let own = matches!(owner, OwnerKey::Campaign(_));
        let root = match owner {
            OwnerKey::Campaign(id) => &self.campaign.as_ref().filter(|c| c.id == id)?.path,
            OwnerKey::Package(id) => &self.modules.iter().find(|m| m.id == id)?.path,
            OwnerKey::Builtin => return None,
        };
        let at = self.at_location(Folder::from(&owner), path);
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
        // A load reads no symbolic link, and this path refuses one.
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
        if old.is_some_and(|old| old.duplicate_identity.is_some()) {
            return None;
        }
        let stamp = world::Stamp::at(&file).filter(|_| !external);
        match stamp {
            Some(stamp) => seen.insert(file.clone(), stamp),
            None => seen.remove(&file),
        };
        if at.is_some() && !file.exists() {
            return (own && old?.in_world()).then_some((at, None));
        }
        if old.is_none() {
            let [stem, _] = file_keys(path);
            if !own
                || !splat::content::is_note_file(std::path::Path::new(path))
                || splat::character::campaign_package::in_folder(path)
                || path.split('/').any(|part| part.starts_with('.'))
                || self.broken_paths.position(path).is_some()
                || self.session_names.contains_key(&stem)
                || self
                    .named_items(&stem)
                    .any(|at| self.items[at].note_role() == Some(Role::Session))
            {
                return None;
            }
        }
        let text = std::fs::read_to_string(&file).ok()?;
        let (splat_note, problems) = splat::content::file_reading(path, &text);
        if !problems.is_empty() || old.is_some_and(|old| splat_note == old.is_note()) {
            return None;
        }
        let item = if splat_note {
            let mut entry = Entry::parse(path, &text).ok()?;
            let kind = old.map_or("world", |old| &old.entry.kind);
            let explicit = entry.fields.get("splat_requires");
            let needs = requirements(&entry)?;
            if entry.kind != kind
                || (old.is_none() && entry.key.is_some())
                || explicit != old.and_then(|old| old.entry.fields.get("splat_requires"))
                || entry.fields.values().any(has_link_mapping)
                || explicit.is_some()
                    && (!entry.flags.is_empty() || !self.still_available(at?, &entry, &needs))
            {
                return None;
            }
            if let Some(old) = old {
                if needs != requirements(&old.entry)? {
                    return None;
                }
                // Roster roles can change without changing the requirements.
                if kind == "encounter"
                    && !self.duplicate_world.is_empty()
                    && !crate::library::roster(&old.entry).eq(crate::library::roster(&entry))
                {
                    return None;
                }
            }
            splat::content::list_formats::resolve(
                &mut entry,
                &splat::content::formats::Readable::new(std::iter::empty()),
                &text,
            );
            let name = old.map_or(CAMPAIGN_OWNER, |old| &old.owner).to_owned();
            let folder = Folder::from(&owner);
            let mut item = entry_item(entry, name, folder, None, &self.session_names);
            item.name_shared = old.is_some_and(|old| old.name_shared);
            item.file_clue = old.and_then(|old| old.file_clue.clone());
            if item.entry.kind == "world" && self.campaign.is_some() {
                let text = own.then_some(text.as_str());
                finish_world_entry(&mut item, text, &self.images, &self.session_names);
            } else if own {
                item.source_text = Some(text_hash(&text));
            }
            item
        } else {
            let note = world::plain_note(root, &sessions, &file, Some(self), || Some(text))?;
            let role = old.map_or(Some(Role::World), |old| old.note_role());
            if Some(note.role) != role || note.path != path || note.role == Role::Transcript {
                return None;
            }
            let item = note_item(note, &self.images, &self.session_names);
            if old.is_some_and(|old| old.note != item.note) {
                return None;
            }
            item
        };
        Some((at, Some(item)))
    }

    /// Put the item at its position with its words. The connections follow after.
    fn put(&mut self, at: usize, item: Item) {
        let item = Arc::new(item);
        let previous = self.items.get(at);
        if let Some(old) = previous {
            old.spelling(&mut self.spelling, false);
        }
        item.spelling(&mut self.spelling, true);
        if let Some(words) = self.link_words.get_mut() {
            words.replace(at, |add| link_texts(&item, add));
        }
        if item.is_note() {
            // A move takes the old path's property warning with it.
            let old = previous.and_then(|note| note.property_fault());
            let new = item.property_fault();
            if old != new {
                if let Some(old) = old
                    && let Ok(at) = self.errors.binary_search(&old)
                {
                    self.errors.remove(at);
                }
                if let Some(new) = new {
                    self.errors.insert_ord(new);
                }
            }
        }
        let old = self
            .items
            .get(at)
            .map_or_else(Vec::new, |item| name_words(item));
        self.name_words.replace(at, &old, &name_words(&item));
        let location = item.location().is_some();
        if location != self.locations.contains(number(at)) {
            let locations = Arc::make_mut(&mut self.locations);
            if location {
                locations.insert(number(at));
            } else {
                locations.remove(number(at));
            }
        }
        let facets = facets_of(&item);
        let (lines, new) = (&mut self.shelf.lines, facets.as_ref());
        lines.replace(at, |add| shelf_words(&item, new, add));
        self.texts.replace(at, |add| text_words(&item, add));
        let old = self.items.get(at).map(Arc::as_ref);
        self.world_order.replace(at, old, &item);
        self.field_uses.replace(old, &item);
        self.headings.replace(at, old, &item);
        if at == self.facets.len() {
            self.facets.push_back(None);
        }
        let old = std::mem::replace(&mut self.facets[at], facets);
        let new = self.facets[at].as_ref();
        if old.as_ref() != new {
            self.shelf.facts.apply(at as u32, old.as_ref(), new);
            if item.in_world() {
                creature_filter::change_choices(
                    Arc::make_mut(&mut self.world_choices),
                    old.as_ref(),
                    new,
                );
            }
        }
        if let Some(entry) = item.indexed_body() {
            Arc::make_mut(&mut self.bodies).change(at, Some(entry));
        }
        if at == self.items.len() {
            self.items.push_back(item);
        } else {
            self.items[at] = item;
        }
    }

    /// A change that no other note's words can depend on.
    fn patch(&mut self, at: usize, item: Item, reordered: bool) {
        let before = self.sources_named(at, &self.items[at]);
        self.put(at, item);
        if self.items[at].indexed_body().is_none() {
            self.reconnect(at, before, reordered);
        }
    }

    /// Its old targets still have the same IDs, even if the words no longer lead there.
    fn reconnect(&mut self, at: usize, before: BTreeMap<usize, Vec<Mention>>, reordered: bool) {
        let mut targets: Vec<usize> = before.into_keys().collect();
        let ids = targets.iter().map(|&at| self.items[at].entry.id).collect();
        let item = self.items[at].clone();
        let outgoing = self.swap_mentions(at, ids);
        if !item.has_mentions() {
            return;
        }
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
        if let Some(mut faults) = self.note_faults.take() {
            faults.changed(at, self, reordered);
            let _ = self.note_faults.set(faults);
        }
    }

    /// Replace what the page at `at` mentions. `ids` are the notes that it mentioned before.
    fn swap_mentions(&mut self, at: usize, ids: Vec<Uuid>) -> Vec<usize> {
        let new = self.sources_named(at, &self.items[at]);
        let outgoing = new.keys().copied().collect();
        // A target can move. An old ID with no new lines loses just this source.
        let mut rows: BTreeMap<_, Vec<Mention>> =
            ids.into_iter().map(|id| (id, Vec::new())).collect();
        for (target, lines) in new {
            rows.entry(self.items[target].entry.id)
                .or_default()
                .extend(lines);
        }
        for (id, lines) in rows {
            let key = (id, at);
            let old = self.mentions.get(&key);
            #[cfg(test)]
            MENTIONS_VISITED
                .set(MENTIONS_VISITED.get() + old.map_or(0, |row| row.len()) + lines.len());
            if lines.is_empty() {
                self.mentions.remove(&key);
            } else if old.map(AsRef::as_ref) != Some(lines.as_slice()) {
                self.mentions.insert(key, lines.into());
            }
        }
        outgoing
    }

    fn sources_named(&self, at: usize, source: &Item) -> BTreeMap<usize, Vec<Mention>> {
        let file = NoteFile::of(&source.entry);
        let mut linked = Vec::new();
        for (number, line) in source.lines.iter().enumerate() {
            let targets = line.resolved_targets(self, Some(&file));
            let targets = targets.filter(|&target| self.items[target].has_mentions());
            linked.extend(targets.map(|target| (number, target)));
        }
        let mut found = self.mention_matcher.of_source(self, at, source, &linked);
        for target in self.property_targets(source).filter(|&target| target != at) {
            let whole = Mention {
                source: at,
                line: None,
            };
            found.entry(target).or_insert_with(|| vec![whole]);
        }
        found
    }

    /// The notes that the properties of a note link. The World fields have lists of their own.
    pub(crate) fn property_targets(&self, item: &Item) -> impl Iterator<Item = usize> {
        let mut found = Vec::new();
        if item.is_private() {
            let file = NoteFile::of(&item.entry);
            for (key, value) in item.entry.fields.iter() {
                if key.as_str() != Some("splat_world") {
                    splat::content::uses::property_links(value, &mut |link| {
                        if let Go::Item(target, _) = self.resolve_link(link, Some(&file)) {
                            found.push(target);
                        }
                    });
                }
            }
        }
        let found = found.into_iter();
        found.filter(|&target| self.items[target].has_mentions())
    }

    fn compare_link_targets(&self, next: &mut Self) {
        let mut changed = HashSet::new();
        for (before, after) in [(self, &*next), (&*next, self)] {
            let none =
                |name: &&String| before.named(name).is_empty() != after.named(name).is_empty();
            changed.extend(before.tables.names.keys().filter(none).cloned());
            let keys = before.tables.key_files.keys();
            let gone = |key: &&String| !after.tables.key_files.contains_key(*key);
            changed.extend(keys.filter(gone).cloned());
            let ids = before.tables.id_files.keys();
            let gone = |id: &&Uuid| after.position(**id).is_none();
            changed.extend(ids.filter(gone).map(Uuid::to_string));
        }
        if changed.is_empty() {
            next.link_generation = self.link_generation;
            next.changed_links = self.changed_links.clone();
        } else {
            next.changed_links = Some((self.link_generation, Arc::new(changed)));
        }
    }
}
