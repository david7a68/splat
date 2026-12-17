//! Follow a create, restore or move without renumbering unrelated items. Keep the
//! ordinary edit path for stable files. Cross-catalogue changes still need a load.
use super::{ContentIndex, Item, Mention, MentionMatcher, exact_names, world};
use crate::library::{FileId, OwnerKey};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use uuid::Uuid;

/// Names added since the last full load, in batches of 1, 2, 4, ... notes.
/// A source visits at most one matcher of each size. A move supersedes the
/// old target even if a larger batch still contains its former name.
#[derive(Clone, Default)]
pub(super) struct Names {
    batches: Vec<Option<Arc<MentionMatcher>>>,
    latest: imbl::HashMap<usize, usize>,
}

impl Names {
    pub(super) fn is_empty(&self) -> bool {
        self.latest.is_empty()
    }

    fn add(&mut self, index: &ContentIndex, at: usize) {
        let mut targets = vec![at];
        let mut slot = 0;
        while let Some(Some(batch)) = self.batches.get_mut(slot).map(Option::take) {
            targets.extend(
                batch
                    .targets
                    .iter()
                    .copied()
                    .filter(|target| self.latest.get(target) == Some(&slot)),
            );
            slot += 1;
        }
        targets.sort_unstable();
        targets.dedup();
        for &target in &targets {
            self.latest.insert(target, slot);
        }
        if slot == self.batches.len() {
            self.batches.push(None);
        }
        self.batches[slot] = Some(Arc::new(MentionMatcher::for_targets(index, targets)));
    }
}

impl Item {
    pub(super) fn exact_names(&self) -> impl Iterator<Item = String> {
        // A section can be a search hit without naming a file.
        (!self.is_heading())
            .then(|| exact_names(&self.entry.name))
            .into_iter()
            .flatten()
            .chain(
                self.in_world()
                    .then(|| world::aliases(&self.entry))
                    .into_iter()
                    .flatten()
                    .map(str::to_lowercase),
            )
    }
}

fn compare(
    items: &imbl::Vector<Arc<Item>>,
    changed: &imbl::HashMap<usize, usize>,
    left: usize,
    right: usize,
) -> std::cmp::Ordering {
    if changed.is_empty() || (!changed.contains_key(&left) && !changed.contains_key(&right)) {
        return left.cmp(&right);
    }
    items[left]
        .name_order()
        .cmp(&items[right].name_order())
        .then(left.cmp(&right))
}

impl ContentIndex {
    pub fn compare_items(&self, left: usize, right: usize) -> std::cmp::Ordering {
        compare(&self.items, &self.appended.latest, left, right)
    }

    pub fn sort_positions(&self, positions: &mut [usize]) {
        positions.sort_by(|&a, &b| self.compare_items(a, b));
    }

    /// The same order as WorldLists::follow. These snapshots share their
    /// persistent vectors. A picker never owns a reference to the whole index.
    pub(super) fn choice_order(
        &self,
        places_first: bool,
    ) -> impl Fn(&usize, &usize) -> std::cmp::Ordering + use<> {
        let items = self.items.clone();
        let changed = self.appended.latest.clone();
        move |&a, &b| {
            let group = |at: usize| {
                places_first && world::world_type(&items[at].entry) != world::WorldType::LOCATION
            };
            group(a)
                .cmp(&group(b))
                .then_with(|| compare(&items, &changed, a, b))
        }
    }

    pub(super) fn sources_named(&self, at: usize, source: &Item) -> Vec<(usize, Vec<Mention>)> {
        let mut found = Vec::new();
        let destinations = self.line_destinations(source);
        let mut visit = |batch: &MentionMatcher, slot| {
            for (target, lines) in batch.of_source(at, source, &destinations, &mut HashMap::new()) {
                let position = batch.targets[target];
                if self.appended.latest.get(&position).copied() == slot {
                    found.push((position, lines));
                }
            }
        };
        visit(&self.mention_matcher, None);
        for (slot, batch) in self.appended.batches.iter().enumerate() {
            if let Some(batch) = batch {
                visit(batch, Some(slot));
            }
        }
        found
    }
}

/// Target names whose set of matches can change and sources whose links need
/// resolving. The usual create has one position and no other sources.
#[derive(Default)]
struct Touched {
    names: HashSet<String>,
    ids: HashSet<Uuid>,
    pages: BTreeSet<usize>,
    titles: HashSet<String>,
}

impl Touched {
    fn target(&mut self, item: &Item) {
        self.ids.insert(item.entry.id);
        self.titles.insert(item.entry.name.clone());
        self.names
            .extend(splat::content::links::names_of(&item.entry));
        self.names.extend(
            world::aliases(&item.entry)
                .into_iter()
                .map(str::to_lowercase),
        );
        self.names.insert(item.lower.clone());
    }
}

impl ContentIndex {
    /// A new campaign file, possibly the destination of a move. If the batch
    /// changes package ownership, dependencies, duplicate identities or the
    /// structure of other kinds of file, discard the tentative snapshot.
    pub(super) fn follow_world_files(
        &mut self,
        files: &BTreeSet<FileId>,
        previous: &Self,
    ) -> Option<()> {
        let campaign = self.campaign.clone()?;
        let owner = OwnerKey::Campaign(campaign.id);
        if !self.duplicate_world.is_empty() || !self.mention_matcher.shared_ids.is_empty() {
            // A sync conflict gives each copy a temporary path id. The UUID
            // that the files claim may have no row in by_id.
            return None;
        }
        let mut old = None;
        let mut new = Vec::new();
        let mut edits = Vec::new();
        for (who, path) in files {
            if *who != owner
                || !splat::content::is_note_file(std::path::Path::new(path))
                || splat::character::campaign_package::in_folder(path)
            {
                return None;
            }
            let [stem, _] = super::file_keys(path);
            if self.session_names.contains_key(&stem)
                || self.files.get(&stem).is_some_and(|rows| {
                    rows.iter()
                        .any(|&at| self.items[at].note_role() == Some(world::Role::Session))
                })
            {
                // The bare session name in other notes' text depends on the
                // number of files with this stem, in either direction.
                return None;
            }
            if let Some(at) = self.campaign_file(campaign.id, path) {
                if crate::library::note_path(&campaign.path, path)
                    .ok()?
                    .try_exists()
                    .ok()?
                {
                    edits.push(path);
                } else if old.replace(at).is_some() {
                    return None;
                }
            } else {
                new.push(path);
            }
        }
        if new.is_empty() || (old.is_some() && new.len() != 1) {
            return None;
        }
        let mut touched = Touched::default();
        for path in new {
            let (item, seen) = self.read_world_file(path)?;
            let at = old.unwrap_or(self.items.len());
            if let Some(old) = old {
                let was = &self.items[old];
                if !was.in_world()
                    || was.source != item.source
                    || was.duplicate_identity
                    || was.entry.key.is_some()
                    || self
                        .by_lower
                        .get(&was.lower)
                        .is_some_and(|rows| rows.iter().any(|&row| self.items[row].is_builtin()))
                    || (!was.is_world_note() && was.entry.id != item.entry.id)
                    || world::world_type(&was.entry) != world::world_type(&item.entry)
                    || (was.is_world_note() && !world::headings(&was.entry.body).is_empty())
                    || was.entry.fields.contains_key("splat_requires")
                    || !matches!(splat::content::required_references(&was.entry), splat::content::Requirements::Known(ref r) if r.is_empty())
                {
                    return None;
                }
                touched.target(was);
                touched.pages.extend(self.mentions_of(was.entry.id));
                self.forget_target(old);
            }
            if self.by_id.contains_key(&item.entry.id)
                || self.package_owners.contains_key(&item.entry.id)
                || self.duplicate_world.contains_key(path)
                || self.broken_world.iter().any(|(broken, _)| broken == path)
                || self
                    .by_lower
                    .get(&item.lower)
                    .is_some_and(|rows| rows.iter().any(|&row| self.items[row].is_builtin()))
            {
                return None;
            }
            touched.target(&item);
            touched.pages.insert(at);
            self.files_seen.read(campaign.path.join(path), Some(seen));
            self.register_target(at, owner, item)?;
        }
        for path in edits {
            match self.follow_step(owner, path) {
                super::FollowStep::Patch {
                    at,
                    item,
                    seen: (file, stamp),
                    errors,
                } => {
                    if !errors.is_empty()
                        || (!item.in_world() && item.note_role() != Some(world::Role::Session))
                    {
                        return None;
                    }
                    self.files_seen.read(file, stamp);
                    self.revise(at, *item);
                    touched.pages.insert(at);
                }
                // A changed parent or group may be the very note just made.
                super::FollowStep::ReloadNote {
                    at,
                    item,
                    seen: (file, stamp),
                    ..
                } => {
                    let was = &previous.items[at];
                    if !item.in_world()
                        || item.source != super::Source::Entry
                        || super::identity(was).0 != super::identity(&item).0
                        || world::world_type(&was.entry) != world::world_type(&item.entry)
                        || world::when(&was.entry) != world::when(&item.entry)
                        || was.entry.fields.contains_key("splat_requires")
                        || item.entry.fields.contains_key("splat_requires")
                        || !matches!((splat::content::required_references(&was.entry), splat::content::required_references(&item.entry)),
                            (splat::content::Requirements::Known(a), splat::content::Requirements::Known(b)) if a == b)
                    {
                        return None;
                    }
                    self.files_seen.read(file, stamp);
                    self.revise(at, *item);
                    touched.pages.insert(at);
                }
                _ => return None,
            }
        }
        let mut changed = HashSet::new();
        // The catalogue replaces a resolved requirement with its target id.
        // A move or a second match can invalidate that choice even when the
        // requesting file no longer contains the target name in its fields.
        for key in &touched.names {
            touched.ids.extend(
                previous
                    .link_names
                    .get(key)
                    .into_iter()
                    .flatten()
                    .map(|&at| previous.items[at].entry.id),
            );
        }
        for id in &touched.ids {
            if self.position(*id) != previous.position(*id) {
                changed.insert(id.to_string());
            }
            touched.names.insert(id.to_string());
        }
        for key in touched.names.iter().filter(|key| !key.is_empty()) {
            if self.named(key).is_empty() != previous.named(key).is_empty() {
                changed.insert(key.clone());
            }
            // Only files which mention a changed name, id or path can have
            // acquired or lost a link, including an unresolved request.
            touched.pages.extend(previous.world_checks.requesters(key));
            touched.pages.extend(self.link_words().holding_phrase(key));
            touched.pages.extend(
                self.world_words
                    .holding_phrase(key)
                    .into_iter()
                    .map(|doc| self.world[doc]),
            );
        }
        if touched.pages.iter().any(|&at| {
            let fields = &self.items[at].entry.fields;
            fields.contains_key("splat_requires") || fields.values().any(super::has_link_mapping)
        }) {
            // Only the catalogue resolves requirements and linked fields,
            // including a formerly missing dependency that now exists.
            return None;
        }
        if !changed.is_empty() {
            self.changed_links = Some((previous.link_generation, Arc::new(changed)));
            self.link_generation = self.generation;
        }
        for title in touched.titles {
            let rows: Vec<_> = self
                .by_lower
                .get(&title.to_lowercase())
                .into_iter()
                .flatten()
                .copied()
                .filter(|&at| {
                    let item = &self.items[at];
                    item.in_world() && item.private && item.entry.name == title
                })
                .collect();
            let labels = Arc::make_mut(&mut self.shared_world_names);
            for at in &rows {
                labels.remove(at);
            }
            let updated = self.labels_of(std::iter::once(rows));
            Arc::make_mut(&mut self.shared_world_names).extend(updated);
        }
        self.follow_connections(previous, touched.pages, touched.names)
    }

    /// A file contributes exactly the same item as a scan. Registration and
    /// stamp checks apply to plain Markdown and typed entries alike.
    fn read_world_file(&self, path: &str) -> Option<(Item, world::Stamp)> {
        let root = &self.campaign.as_ref()?.path;
        let file = crate::library::note_path(root, path).ok()?;
        let sessions = self
            .timeline_folder
            .clone()
            .unwrap_or_else(|| root.join(crate::session_notes::DEFAULT_FOLDER));
        if file.starts_with(&sessions)
            || path.split('/').any(|part| part.starts_with('.'))
            || self
                .modules
                .iter()
                .any(|module| file.starts_with(&module.path))
        {
            return None;
        }
        let stamp = world::Stamp::of(&file)?;
        let text = std::fs::read_to_string(&file).ok()?;
        if world::Stamp::of(&file)? != stamp {
            return None;
        }
        let (typed, errors) = splat::content::file_reading(path, &text);
        if !errors.is_empty() {
            return None;
        }
        let item = if typed {
            let mut entry = splat::content::Entry::parse(path, &text).ok()?;
            if entry.kind != "world"
                || entry.key.is_some()
                || entry.fields.contains_key("splat_requires")
                || entry.fields.values().any(super::has_link_mapping)
                || !matches!(splat::content::required_references(&entry), splat::content::Requirements::Known(ref r) if r.is_empty())
            {
                return None;
            }
            splat::content::list_formats::resolve(
                &mut entry,
                &splat::content::formats::Readable::new(std::iter::empty()),
                &text,
            );
            let mut item = super::entry_item(
                entry,
                super::ItemSource {
                    owner: super::CAMPAIGN_OWNER.into(),
                    private: true,
                    builtin: false,
                    duplicate_identity: false,
                    session_names: &self.session_names,
                },
            );
            super::finish_world_entry(&mut item, Some(&text), &self.images, &self.session_names);
            item
        } else {
            let note = world::plain_note(root, &sessions, &file, Some(self), || Some(text))?;
            if note.role != world::Role::World
                || note.path != path
                || note.properties.as_ref().is_some_and(|p| p.error.is_some())
            {
                return None;
            }
            let mut items = super::note_items(
                note,
                super::CAMPAIGN_OWNER,
                &self.images,
                &self.session_names,
            );
            // Extra plain Markdown headings have their own Lookup positions.
            if items.len() != 1 {
                return None;
            }
            items.pop()?
        };
        Some((item, stamp))
    }
}

impl ContentIndex {
    fn revise(&mut self, at: usize, item: Item) {
        self.change_letters(at, false);
        self.items[at].spelling(&mut self.spelling, false);
        self.items[at] = Arc::new(item);
        self.index_item(at);
        self.change_letters(at, true);
    }

    fn index_item(&mut self, at: usize) {
        let item = Arc::clone(&self.items[at]);
        item.spelling(&mut self.spelling, true);
        if let Some(words) = self.link_words.get_mut() {
            words.replace(at, |add| super::link_texts(&item, add));
        }
        if let Ok(doc) = self.world.binary_search(&at) {
            self.patch_words(at, doc, &item);
        }
    }

    fn forget_target(&mut self, at: usize) {
        self.change_letters(at, false);
        let item = &self.items[at];
        let id = item.entry.id;
        if item.entry.kind == "world" {
            Arc::make_mut(&mut self.world_lists).type_folders.change(
                &item.entry.path,
                world::world_type(&item.entry),
                false,
            );
        }
        self.mentions.remove(&id);
        self.history.remove(&id);
        self.groups.remove(&id);
        Arc::make_mut(&mut self.shared_world_names).remove(&at);
        if let Some(campaign) = self.campaign.as_ref() {
            Arc::make_mut(&mut self.locations)
                .remove(&(OwnerKey::Campaign(campaign.id), item.entry.path.clone()));
            self.files_seen
                .0
                .remove(&campaign.path.join(&item.entry.path));
        }
        Arc::make_mut(&mut self.by_id).remove(&id);
        Arc::make_mut(&mut self.id_files).remove(&id);
        Arc::make_mut(&mut self.package_owners).remove(&id);
        if let Some(usable) = &mut self.usable {
            usable.remove(&id);
        }
        item.spelling(&mut self.spelling, false);
        self.short_names.remove(at, item);
        for key in item.exact_names() {
            if let Some(count) = self.exact_names.get_mut(&key) {
                *count -= 1;
                if *count == 0 {
                    self.exact_names.remove(&key);
                }
            }
        }
        let remove = |map: &mut imbl::HashMap<String, Vec<usize>>, key: &str| {
            if let Some(rows) = map.get_mut(key) {
                rows.retain(|&row| row != at);
                if rows.is_empty() {
                    map.remove(key);
                }
            }
        };
        remove(Arc::make_mut(&mut self.by_lower), &item.lower);
        for key in splat::content::links::names_of(&item.entry) {
            remove(Arc::make_mut(&mut self.link_names), &key);
        }
        for key in item.file_keys().into_iter().chain(
            world::aliases(&item.entry)
                .into_iter()
                .map(str::to_lowercase),
        ) {
            remove(Arc::make_mut(&mut self.files), &key);
        }
    }

    fn register_target(&mut self, at: usize, owner: OwnerKey, item: Item) -> Option<()> {
        let fresh = at == self.items.len();
        let id = item.entry.id;
        Arc::make_mut(&mut self.locations).insert((owner, item.entry.path.clone()), at);
        Arc::make_mut(&mut self.by_id).insert(id, at);
        Arc::make_mut(&mut self.id_files).insert(id, vec![at]);
        if item.entry.kind == "world" {
            Arc::make_mut(&mut self.package_owners).insert(id, self.campaign.as_ref()?.id);
            self.usable.as_mut()?.insert(id);
        }
        let add = |map: &mut imbl::HashMap<String, Vec<usize>>, key: String| {
            let rows = map.entry(key).or_default();
            if let Err(slot) = rows.binary_search(&at) {
                rows.insert(slot, at);
            }
        };
        add(Arc::make_mut(&mut self.by_lower), item.lower.clone());
        for key in splat::content::links::names_of(&item.entry) {
            add(Arc::make_mut(&mut self.link_names), key);
        }
        for key in item.file_keys().into_iter().chain(
            world::aliases(&item.entry)
                .into_iter()
                .map(str::to_lowercase),
        ) {
            add(Arc::make_mut(&mut self.files), key);
        }
        self.short_names.add(at, &item);
        for key in item.exact_names() {
            *self.exact_names.entry(key).or_default() += 1;
        }
        if fresh {
            Arc::make_mut(&mut self.sections)
                .entry(item.section.label().to_lowercase())
                .or_default()
                .push_back(at);
            Arc::make_mut(&mut self.world).push_back(at);
            self.items.push_back(Arc::new(item));
        } else {
            self.items[at] = Arc::new(item);
        }
        self.index_item(at);
        let mut names = std::mem::take(&mut self.appended);
        names.add(self, at);
        self.appended = names;
        self.change_letters(at, true);
        let mut lists = std::mem::take(&mut self.world_lists);
        let choices = Arc::make_mut(&mut lists);
        choices.filter.put(self, at);
        let entry = &self.items[at].entry;
        if entry.kind == "world" {
            let kind = world::world_type(entry);
            choices.type_folders.change(&entry.path, kind.clone(), true);
            if !kind.is_none() && kind.definition().is_none() {
                choices
                    .custom_types
                    .put_by(kind.clone(), kind.as_str().to_owned(), None, Ord::cmp);
            }
            let put = |list: &mut Arc<super::ChoiceList<Uuid>>, places_first| {
                let compare = self.choice_order(places_first);
                let positions = self.by_id.clone();
                Arc::make_mut(list).put_by(
                    id,
                    entry.name.clone(),
                    Some(entry.path.clone()),
                    move |a, b| compare(&positions[a], &positions[b]),
                );
            };
            put(&mut choices.notes, false);
            put(&mut choices.places, true);
            if world::SuggestedPlace::eligible(self, at) {
                put(&mut choices.parents, false);
            }
            if kind == world::WorldType::NPC {
                put(&mut choices.members, false);
            }
        }
        self.world_lists = lists;
        Some(())
    }
}

impl ContentIndex {
    fn follow_connections(
        &mut self,
        previous: &Self,
        pages: BTreeSet<usize>,
        names: HashSet<String>,
    ) -> Option<()> {
        // Replacing each source's requests and reverse links separately can
        // walk one long list once per source. Bound that work for a common
        // name. Only the relationships need rebuilding, never the files.
        const MAX_SEPARATE_EDITS: usize = 64;
        if pages.len() > MAX_SEPARATE_EDITS {
            self.build_connections();
            return Some(());
        }
        let mut endpoints = BTreeSet::new();
        let mut stories = std::mem::take(&mut self.stories);
        let faults = self.note_faults.take();
        for &at in &pages {
            let item = &self.items[at];
            if !item.in_world() && item.note_role() != Some(world::Role::Session) {
                continue;
            }
            let old_mentions = previous
                .items
                .get(at)
                .map(|old| previous.sources_named(at, old))
                .unwrap_or_default();
            endpoints.extend(self.follow_mentions(at, old_mentions));
            if self.items[at].in_world() {
                self.update_edges(previous, at, &mut endpoints)?;
                self.patch_fault(at);
                stories.changed(self, at);
            }
        }
        self.stories = stories;
        if let Some(mut faults) = faults {
            faults.follow(self, &pages);
            let _ = self.note_faults.set(faults);
        }
        let mut checks = std::mem::take(&mut self.world_checks);
        for id in endpoints {
            if let Some(at) = self.position(id).filter(|&at| self.items[at].in_world()) {
                let history = self.find_history(id);
                if history.is_empty() {
                    self.history.remove(&id);
                } else {
                    self.history.insert(id, history);
                }
                let linked = self.inside.contains_key(&id)
                    || self.residents.contains_key(&id)
                    || self.members.contains_key(&id)
                    || self.place_of(id).is_some()
                    || self.world_target(&self.items[at].entry, "home").is_some()
                    || self
                        .groups_of(&self.items[at].entry)
                        .iter()
                        .any(|(_, target)| target.is_some());
                Arc::make_mut(&mut checks).connection_changed(self, at, linked);
            }
        }
        for name in names {
            let matches = self.link_names.get(&name).into_iter().flatten().copied();
            Arc::make_mut(&mut checks).name_changed(self, name, matches);
        }
        self.world_checks = checks;
        Some(())
    }

    /// Only the places above a fault can change its position relative to
    /// the other faults. Include each such ancestor once for the tree walk.
    pub(crate) fn fault_order(&self, notes: impl Iterator<Item = usize>) -> Vec<usize> {
        let faults: BTreeSet<_> = notes.collect();
        let mut rows = BTreeSet::new();
        for &at in &faults {
            let mut current = at;
            while rows.insert(current) && self.world_group_key(current).0 == 1 {
                let Some(parent) = self.parent(current) else {
                    break;
                };
                if self.world_group_key(parent).0 != 1 {
                    break;
                }
                current = parent;
            }
        }
        self.group_notes(rows)
            .into_values()
            .flatten()
            .filter_map(|(at, _)| faults.contains(&at).then_some(at))
            .collect()
    }

    fn update_edges(
        &mut self,
        previous: &Self,
        at: usize,
        endpoints: &mut BTreeSet<Uuid>,
    ) -> Option<()> {
        let entry = &self.items[at].entry;
        let id = entry.id;
        endpoints.insert(id);
        let old = previous.items.get(at).map(|item| &item.entry);
        let groups = self.find_groups(entry);
        if groups.is_empty() {
            self.groups.remove(&id);
        } else {
            self.groups.insert(id, groups.clone());
        }
        let old_parent = old.and_then(|old| previous.place_of(old.id));
        let new_parent = self.parent(at);
        if old_parent != new_parent {
            if old.is_some_and(|old| previous.in_place_loop(old.id)) {
                return None;
            }
            let mut ancestor = new_parent;
            let mut seen = HashSet::new();
            while let Some(parent) = ancestor {
                if parent == at || !seen.insert(parent) {
                    return None;
                }
                ancestor = self.parent(parent);
            }
        }
        let home = self.world_target(entry, "home");
        let mut patch =
            |table: &mut imbl::HashMap<Uuid, Vec<usize>>, was: &[usize], now: &[usize]| {
                for &target in was {
                    let id = previous.items[target].entry.id;
                    endpoints.insert(id);
                    if let Some(rows) = table.get_mut(&id) {
                        rows.retain(|&row| row != at);
                        if rows.is_empty() {
                            table.remove(&id);
                        }
                    }
                }
                for &target in now {
                    let id = self.items[target].entry.id;
                    endpoints.insert(id);
                    let rows = table.entry(id).or_default();
                    let slot = rows.partition_point(|&other| {
                        self.items[other].name_order() < self.items[at].name_order()
                    });
                    rows.insert(slot, at);
                }
            };
        patch(
            &mut self.inside,
            old_parent.as_slice(),
            new_parent.as_slice(),
        );
        patch(
            &mut self.residents,
            old.and_then(|old| previous.world_target(old, "home"))
                .as_slice(),
            home.as_slice(),
        );
        let members = |items: &[(String, Option<usize>)]| {
            items
                .iter()
                .filter_map(|(_, group)| group.filter(|&pos| pos != at))
                .collect::<Vec<_>>()
        };
        patch(
            &mut self.members,
            &members(old.map_or(&[], |old| previous.groups_of(old))),
            &members(&groups),
        );
        Some(())
    }
}
