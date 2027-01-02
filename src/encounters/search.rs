//! What the finder beside the roster offers: creatures, the party and saved groups.

mod creatures;

use super::*;
use crate::content_workspace::{DuplicateCopy, PackageEntry};
use crate::lookup::{ContentIndex, EntryFile, Folder, Origin};
use crate::matching::shelf::Shelf;
use crate::matching::{Rank, SearchIndex, asked};
pub(super) use creatures::CreatureIndex;
use creatures::ResultRows;
use splat::content::creature_filter::FactIndex;
use splat_content_ui::requests::Ask;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultSort {
    #[default]
    Name,
    Cr,
    Recent,
}

#[derive(Clone)]
pub struct ResultRow {
    creature: Arc<Creature>,
    pub in_roster: bool,
}

impl std::ops::Deref for ResultRow {
    type Target = Creature;
    fn deref(&self) -> &Creature {
        &self.creature
    }
}

/// The names and facts of the creatures. The first search after a read makes it.
fn shelf(creatures: &[Arc<Creature>]) -> Shelf {
    let facets = creatures.iter().map(|creature| creature.facets.as_ref());
    let facts = facets.enumerate();
    Shelf {
        lines: SearchIndex::for_lines(creatures.len(), |at, add| {
            add(&creatures[at].lower);
            let facets = creatures[at].facets.iter();
            facets.for_each(|f| f.texts().for_each(|text| add(&text.to_lowercase())));
            add("creature monster");
        }),
        facts: FactIndex::new(facts.filter_map(|(at, facets)| Some((at as u32, facets?)))),
    }
}

type RosterEntries = HashSet<Uuid>;

#[derive(PartialEq)]
struct Asked {
    list: Revision,
    unlinked: bool,
    words: String,
    filter: Filter,
    sort: ResultSort,
    here: RosterEntries,
    recent: Vec<Uuid>,
}

#[derive(Default)]
pub struct Found {
    pub rows: ResultRows,
    /// Some rows say why they cannot join.
    pub unavailable: bool,
    /// No name holds the words as typed: these are close to them.
    pub close_names: bool,
    /// How many the DM asked for: `6 ghoul`.
    count: Option<u64>,
    /// The words that found the rows, with no count.
    words: String,
}

impl Found {
    /// How many of this creature one Add gives.
    pub fn adds(&self, row: &ResultRow) -> u64 {
        self.count.filter(|_| row.can_repeat()).unwrap_or(1)
    }
}

/// `6 ghoul` or `6x ghoul`: the count and the rest.
fn counted(typed: &str) -> Option<(u64, &str)> {
    let (count, rest) = typed.split_once(char::is_whitespace)?;
    let count = count.strip_suffix(['x', '×']).unwrap_or(count);
    let count = count.parse().ok()?;
    let fits = (1..=content::encounter_group::MAX_COUNT).contains(&count);
    (fits && !rest.trim().is_empty()).then(|| (count, rest.trim()))
}

type FileList = Vec<(DuplicateCopy, String, Option<String>)>;
type RepairSearch = (u64, String, Option<Uuid>);

/// Files that share one identity, and the button that gives each its own.
#[derive(Clone)]
pub struct DuplicateRepair {
    pub warning: String,
    pub files: FileList,
}

pub struct UnusedCreature {
    pub name: String,
    pub words: String,
    package: Uuid,
    entry: PackageEntry,
}

#[derive(Default)]
pub(super) struct Finder {
    asked: Option<Asked>,
    found: Arc<Found>,
    replacing: Kept<(Revision, String), ResultRows>,
    repairs: Kept<RepairSearch, Arc<Vec<DuplicateRepair>>>,
    // The only matching name can leave a group that still needs a choice.
    pub(super) continuing: Option<(Uuid, Uuid, String)>,
}

fn starting_words(after: crate::difficulty::Difficulty) -> String {
    match after.rating {
        _ if after.unknown > 0 => "XP not known".into(),
        Some(rating) => rating.form(),
        None => crate::difficulty::xp_words(after.xp),
    }
}

impl Snapshot {
    fn creature_of_file(&self, file: &EntryFile) -> Result<&Arc<Creature>, &'static str> {
        const COPY: &str = "Another file has this entry’s id. Repair the copy first.";
        const OTHER: &str = "Only creatures can join the roster.";
        if file.heading.is_some() {
            return Err("A heading cannot join the roster.");
        }
        if file.folder == Folder::Campaign && self.claimed_paths.contains(&file.path) {
            return Err(COPY);
        }
        let indexed = self.catalogue.entries.get(&file.id).ok_or(OTHER)?;
        let builtin = self.catalogue.modules.first().map(|module| module.id);
        let folder = match indexed.owner {
            _ if indexed.private => Folder::Campaign,
            owner if Some(owner) == builtin => Folder::Builtin,
            owner => Folder::Package(owner),
        };
        if indexed.entry.path != file.path || folder != file.folder {
            return Err(COPY);
        }
        self.creature(file.id)
            .ok_or(match indexed.entry.kind.as_str() {
                "creature" => "This campaign does not use that creature.",
                _ => OTHER,
            })
    }
}

impl Encounter {
    /// Number before sorting moving cards into their own section, just as in Lookup.
    pub fn cards(&self) -> impl Iterator<Item = (&Doc<Team>, String)> {
        let mut counts = HashMap::new();
        for group in &self.groups {
            *counts.entry(links::fold(group.title())).or_insert(0) += 1;
        }
        self.groups.iter().enumerate().map(move |(at, group)| {
            let name = group.title();
            let label = if name.is_empty() {
                format!("Group {}", at + 1)
            } else if counts[&links::fold(name)] > 1 {
                format!("Group {} · {name}", at + 1)
            } else {
                name.to_owned()
            };
            (group, label)
        })
    }
}

impl Row {
    /// The people who can join only once. A creature's display name is free text.
    pub(super) fn roster_identity(&self, snapshot: &Snapshot) -> Option<Uuid> {
        self.npc_id().or_else(|| {
            let id = self.id_in(&snapshot.catalogue)?;
            snapshot.creature(id)?.linked.then_some(id)
        })
    }
}

impl Encounters {
    pub fn results(&mut self, roster: Roster, filter: &Filter) -> Arc<Found> {
        let table = self.add_table(roster);
        let (Some(snapshot), Some(table)) = (&self.snapshot, table) else {
            return Arc::default();
        };
        let recent = self.sort == ResultSort::Recent;
        let asked = Asked {
            list: snapshot.revision,
            unlinked: table != Table::Roster,
            words: self.search.trim().to_lowercase(),
            filter: filter.clone(),
            sort: self.sort,
            here: self
                .rows(table)
                .iter()
                .filter_map(|row| row.roster_identity(snapshot))
                .collect(),
            recent: if recent {
                self.recent.clone()
            } else {
                Vec::new()
            },
        };
        if self.finder.asked.as_ref() != Some(&asked) {
            let found = snapshot.creatures.search(&asked);
            self.finder.found = Arc::new(found);
            self.finder.asked = Some(asked);
        }
        Arc::clone(&self.finder.found)
    }

    pub fn filter_choices(&self, roster: Roster) -> Arc<content::creature_filter::Choices> {
        let unlinked = self.add_table(roster) != Some(Table::Roster);
        let Some(snapshot) = &self.snapshot else {
            return Arc::default();
        };
        // Groups exclude linked sheets. Keep both sets of counts until the catalogue changes.
        let counts = if unlinked {
            &snapshot.group_choices
        } else {
            &snapshot.roster_choices
        };
        let choices = counts.get_or_init(|| {
            let creatures = snapshot.creatures.iter().filter(|c| !unlinked || !c.linked);
            let facets = creatures.filter_map(|creature| creature.facets.as_ref());
            Arc::new(content::creature_filter::choices(facets))
        });
        Arc::clone(choices)
    }

    /// The groups and the roster that take what the finder adds, with the chosen one marked.
    pub fn add_destinations(&self) -> Vec<(Uuid, String, bool)> {
        let Some(draft) = &self.open.draft else {
            return Vec::new();
        };
        draft
            .cards()
            .map(|(group, label)| (group.id, label, draft.add_to == Some(group.id)))
            .collect()
    }

    pub fn choose_destination(&mut self, group: Option<Uuid>) {
        if let Some(draft) = &mut self.open.draft {
            draft.add_to = group;
            self.ask_focus_search();
        }
    }

    pub fn ask_focus_search(&mut self) {
        self.pane = NarrowPane::Add;
        self.ask_search();
    }

    /// The search takes the keyboard, unless the name asks too.
    pub(super) fn ask_search(&mut self) {
        if self.open.focus != Some(EditorFocus::Name) {
            self.open.focus = Some(EditorFocus::Search);
        }
    }

    /// The highest rating of a creature that is not above High when it fights the party alone.
    pub fn rating_that_fits(&self) -> Option<f64> {
        let snapshot = self.snapshot.as_ref()?;
        let draft = self.open.draft.as_ref();
        let levels = draft.map(|draft| snapshot.party_levels(&draft.rows, &draft.more.sides));
        let most = snapshot.scale.most_xp(&levels.unwrap_or_default());
        most.and_then(crate::difficulty::rating_within)
    }

    /// The difficulty of the fight when `count` more of `id` join the roster.
    pub fn fight_after(&self, id: Uuid, count: u64) -> Option<String> {
        let (draft, snapshot) = (self.open.draft.as_ref()?, self.snapshot.as_ref()?);
        if draft.target().is_some() {
            return None;
        }
        let extra = snapshot.catalogue.entries.get(&snapshot.stat_id(id));
        Some(extra.map_or_else(
            || "XP not known".into(),
            |extra| {
                let sides = &draft.more.sides;
                starting_words(snapshot.difficulty(&draft.rows, sides, Some((&extra.entry, count))))
            },
        ))
    }

    /// Count only visible search results, in the table that takes the next Add.
    pub fn copies(&self, roster: Roster, creature: &Creature) -> (u64, &'static str) {
        let (Some(table), Some(snapshot)) = (self.add_table(roster), &self.snapshot) else {
            return (0, "");
        };
        let rows = self.rows(table).iter().filter(|row| {
            row.npc_id().or_else(|| row.id_in(&snapshot.catalogue)) == Some(creature.id)
        });
        let place = if table == Table::Roster {
            "roster"
        } else {
            "group"
        };
        (rows.map(Row::number).sum(), place)
    }

    pub fn row_stat(&self, key: &str) -> Option<(Uuid, Option<String>)> {
        let row = self.row(key)?;
        let snapshot = self.snapshot.as_ref()?;
        let id = row.id_in(&snapshot.catalogue)?;
        let file = snapshot.creatures.member_file(None, id);
        Some((id, file.map(ToString::to_string)))
    }

    /// The creature that a dropped file adds, or why it cannot.
    pub fn drop_adds(&self, roster: Roster, file: &EntryFile) -> Result<Uuid, String> {
        const WAIT: &str = "Wait for the roster to load.";
        let table = self.add_table(roster).ok_or(WAIT)?;
        let creature = self.snapshot.as_ref().ok_or(WAIT)?.creature_of_file(file)?;
        match self.cannot_add(table, creature) {
            Some(why) => Err(why),
            None => Ok(creature.id),
        }
    }

    /// Use the same distinction as the destination menu when two cards share a name.
    pub(super) fn editor_group_label(&self, id: Uuid) -> Option<String> {
        if let Some(group) = self.open.group.as_ref().filter(|group| group.id == id) {
            return Some(shown_name(group.title()).to_owned());
        }
        self.open
            .draft
            .as_ref()?
            .cards()
            .find_map(|(group, label)| (group.id == id).then_some(label))
    }

    // The party.

    /// `None` when all of the party is in the roster, else why the button is not ready.
    pub fn add_party_blocked(&self) -> Option<Option<&'static str>> {
        let snapshot = self.snapshot.as_ref()?;
        let party = snapshot.run_party();
        if party.is_empty() {
            return Some(Some(
                "No party members yet. In Party, choose New character…",
            ));
        }
        let all = self.party_choices("").iter().all(|member| member.in_roster);
        (!all).then_some(None)
    }

    pub fn party_choices(&self, words: &str) -> Vec<ResultRow> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let words = words.trim().to_lowercase();
        let rows = self.rows(Table::Roster);
        let party = snapshot.run_party().iter();
        party
            .filter(|member| member.lower.contains(&words))
            .filter_map(|member| snapshot.creature(member.entry.id))
            .map(|creature| ResultRow {
                creature: Arc::clone(creature),
                in_roster: snapshot.person_rows(rows, creature.id).next().is_some(),
            })
            .collect()
    }

    // Replacing a missing creature.

    /// One page of creatures: the rows, where the page starts, and how many there are.
    pub fn replacement_rows(
        &mut self,
        words: &str,
        start: usize,
        size: usize,
    ) -> (Vec<ResultRow>, usize, usize) {
        let Some(snapshot) = &self.snapshot else {
            return (Vec::new(), 0, 0);
        };
        let key = (snapshot.revision, words.trim().to_lowercase());
        let find = |(_, words): &(_, String)| snapshot.creatures.replacements(words);
        let all = kept(&mut self.finder.replacing, key, find);
        let start = if start < all.len() { start } else { 0 };
        let end = start.saturating_add(size).min(all.len());
        let rows = (start..end).filter_map(|at| all.get(at));
        (rows.collect(), start, all.len())
    }

    // Saved groups.

    /// What the encounter becomes with this group, and the sides that turn.
    pub fn group_after(&self, group: &RunGroup) -> String {
        let sides = self
            .open
            .draft
            .as_ref()
            .map(|draft| Sides::from_encounter(&draft.more.sides));
        let mut words = group.heading(group.xp_in(sides.as_ref().unwrap_or(&group.sides)));
        let (Some(draft), Some(snapshot)) = (&self.open.draft, &self.snapshot) else {
            return words;
        };
        let new = edit::group_rows(group);
        let mut plan = draft.more.clone();
        plan.include_sides(&new, &group.sides);
        let mut rows = draft.rows.clone();
        rows.extend_from_slice(&new);
        let after = starting_words(snapshot.difficulty(&rows, &plan.sides, None));
        words.push_str(&format!(" · After Add: {after}"));
        let sides: BTreeSet<_> = new.iter().map(|row| row.side_now("")).collect();
        for side in sides {
            let role = sides::encounter(&plan.sides, side);
            if role != group.sides.role(side) {
                let relation = if role == Role::Foe {
                    "hostile"
                } else {
                    "neutral"
                };
                let side = design::reader::human_label(side);
                words.push_str(&format!(
                    ". In this encounter, {side} are {relation} to the party."
                ));
            }
        }
        words
    }

    // Creatures that the search cannot offer yet.

    /// Creatures with this name in packages that the campaign does not use.
    pub fn unused_creatures(&mut self, ctx: &StateContext) -> Vec<UnusedCreature> {
        let found = &self.finder.found;
        let words = found.words.clone();
        let typed = !found.rows.is_empty() && !found.close_names;
        let Some(index) = ctx.get(crate::requests::LINK_INDEX) else {
            return Vec::new();
        };
        if typed || words.is_empty() || !self.duplicate_repairs(ctx).is_empty() {
            return Vec::new();
        }
        let name = asked::Asked::read(&words).phrases.into_iter().next();
        index
            .unused_creatures(ctx, &name.unwrap_or_default())
            .iter()
            .filter_map(|&at| {
                let item = &index.items[at];
                let Folder::Package(package) = item.folder else {
                    return None;
                };
                let name = item.name_with_file();
                let owner = &item.owner;
                let subject = if item.file_clue.as_deref() == Some(owner.as_str()) {
                    &item.entry.name
                } else {
                    &name
                };
                let words = format!("{subject} is in {owner}, which this campaign does not use.");
                Some(UnusedCreature {
                    package,
                    name,
                    entry: PackageEntry::of(&item.entry).requiring_manifest(),
                    words,
                })
            })
            .collect()
    }

    /// Choose a creature of another package for this campaign.
    pub fn choose_entry(&mut self, campaigns: &Campaigns, choice: &UnusedCreature) {
        if let Err(why) = self.try_choose_entry(campaigns, choice) {
            self.asks.push(Ask::ReadFiles);
            self.fail(why);
        }
    }

    fn try_choose_entry(
        &mut self,
        campaigns: &Campaigns,
        choice: &UnusedCreature,
    ) -> Result<(), String> {
        let active = self.active.clone().ok_or(STILL_READING)?;
        campaigns.still_open(&Some((active.id, active.path.clone())))?;
        let package = choice.package;
        let mut write = campaigns.choose_in_campaign(active.id, package, Some(&choice.entry))?;
        if write.changed() {
            let name = &choice.name;
            let words = format!("{name} is now chosen for this campaign.");
            let undo = format!("Undo choose {name}");
            let entry = choice.entry.clone();
            self.acts.swap(
                format!("choice:{}", entry.id),
                words,
                undo,
                design::acts::Redo::NoWords,
                move |page| {
                    page.asks.push(Ask::ReadFiles);
                    let now = page.active.as_ref().ok_or(STILL_READING)?;
                    if active.place() != now.place() {
                        return Err(
                            "The campaign folder changed. Check the package choice again.".into(),
                        );
                    }
                    let (document, catalogue) = entry.checked(now, &page.modules, package)?;
                    if write.file() != now.path.join(&document.path) {
                        return Err(
                            "The campaign file moved. Check the package choice again.".into()
                        );
                    }
                    if let Some(why) = page.draft_uses_creature(entry.id) {
                        return Err(why);
                    }
                    write.swap(document, &catalogue.package_names())?;
                    page.read_after_write();
                    Ok(())
                },
            );
        }
        self.read_after_write();
        Ok(())
    }

    pub fn duplicate_repairs(&mut self, ctx: &StateContext) -> Arc<Vec<DuplicateRepair>> {
        let index = ctx.get(crate::requests::LINK_INDEX);
        let Some(index) = index.filter(|index| index.campaign.is_some()) else {
            return Arc::default();
        };
        let words = self.search.trim().to_lowercase();
        let continuing = &mut self.finder.continuing;
        if let Some((owner, id, query)) = continuing
            && (index.campaign.as_ref().map(|c| c.id) != Some(*owner)
                || query.as_str() != words
                || index.world_copies(*id).is_none())
        {
            *continuing = None;
        }
        let key = (
            index.generation(),
            words,
            continuing.as_ref().map(|(_, id, _)| *id),
        );
        kept(&mut self.finder.repairs, key, |(_, words, id)| {
            Arc::new(duplicate_repairs(&index, words, *id))
        })
        .clone()
    }

    /// Give one file its own ID.
    pub fn separate_copy(&mut self, copy: &DuplicateCopy, modules: &[Module]) {
        let Some(active) = self.active.clone() else {
            return;
        };
        self.asks.push(Ask::ReadFiles);
        let made = self
            .check_repair_draft(copy.path())
            .and_then(|()| crate::world::new_identity(&self.world_texts, &active, copy, modules));
        let mut repair = match made {
            Ok(made) => made,
            Err(error) => return self.fail(error),
        };
        self.finder.continuing =
            (copy.count() > 2).then(|| (active.id, copy.id(), self.search.trim().to_lowercase()));
        let path = copy.path().to_owned();
        let id = repair.id();
        self.acts.swap(
            format!("identity:{id}"),
            repair.words().to_owned(),
            format!("Undo separate {path}"),
            design::acts::Redo::NoWords,
            move |page| {
                page.asks.push(Ask::ReadFiles);
                page.check_repair_draft(&path)?;
                let campaign = page.read_now()?;
                if repair.retiring() {
                    page.protect_rosters();
                }
                repair.swap(&page.world_texts, &campaign, &page.modules)?;
                page.read_after_write();
                Ok(())
            },
        );
        self.read_after_write();
    }

    fn check_repair_draft(&self, path: &str) -> Result<(), String> {
        let mut forms = self.editors().filter_map(|open| open.creature.as_ref());
        if forms.any(|form| form.path == path && form.dirty()) {
            return Err(creature::unsaved(path));
        }
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static REPAIR_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn duplicate_repairs(
    index: &ContentIndex,
    words: &str,
    continuing: Option<Uuid>,
) -> Vec<DuplicateRepair> {
    let mut seen = BTreeSet::new();
    let mut repairs = Vec::new();
    let files = index.duplicate_world.keys();
    let mut copies: Vec<_> = files
        .filter_map(|path| index.at_location(Folder::Campaign, path))
        .collect();
    copies.sort_unstable();
    for at in copies {
        #[cfg(test)]
        REPAIR_VISITS.set(REPAIR_VISITS.get() + 1);
        let item = &index.items[at];
        let entry = &item.entry;
        let fights = || entry.kind == "world" && crate::world::fights(entry);
        let Some(copies) = index.duplicate_copies(item) else {
            continue;
        };
        let id = copies[0].id();
        if !(entry.kind == "creature" || fights())
            || (continuing != Some(id) && !entry.name.to_lowercase().contains(words))
            || !seen.insert(id)
        {
            continue;
        }
        let count = copies.len();
        if copies[0].needs_library() {
            repairs.push(DuplicateRepair {
                warning: format!(
                    "{count} files share this ID. {}",
                    DuplicateCopy::CHECK_LIBRARY
                ),
                files: Vec::new(),
            });
            continue;
        }
        let users = index.repair_users(id);
        let files = copies
            .iter()
            .enumerate()
            .filter(|(_, copy)| matches!(copy.kind(), "world" | "creature"))
            .map(|(at, copy)| {
                let help = match copies {
                    [a, b] => {
                        let kept = if a.path() == copy.path() { b } else { a };
                        users.consequence(kept.short_path(), kept.kind(), at == 0)
                    }
                    _ => crate::world::remaining_copies(count),
                };
                let kind = if copy.kind() == "world" {
                    "note"
                } else {
                    "entry"
                };
                let label = format!("Make {} a separate {kind}", copy.short_path());
                (copy.clone(), label, Some(help))
            });
        repairs.push(DuplicateRepair {
            warning: format!("{count} files share this ID."),
            files: files.collect(),
        });
    }
    repairs
}
