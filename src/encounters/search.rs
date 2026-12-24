//! What the finder beside the roster offers: creatures, the party and saved groups.

use super::*;
use crate::content_workspace::DuplicateCopy;
use crate::lookup::{ContentIndex, EntryFile, Folder, Origin};
use crate::matching::shelf::Shelf;
use crate::matching::{Rank, SearchIndex, asked};
use crate::world::IdentityNoun;
use splat::content::creature_filter::FactIndex;
use splat_content::matching::NameList;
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
pub(super) fn shelf(creatures: &[Arc<Creature>]) -> Shelf {
    let facets = creatures.iter().map(|creature| creature.facets.as_ref());
    let facts = facets.enumerate();
    Shelf {
        lines: SearchIndex::new(creatures.len(), |at, add| {
            add(&creatures[at].lower);
            let facets = creatures[at].facets.iter();
            facets.for_each(|f| f.texts().for_each(|text| add(&text.to_lowercase())));
            add("creature monster");
        }),
        facts: FactIndex::new(facts.filter_map(|(at, facets)| Some((at as u32, facets?)))),
    }
}

#[derive(PartialEq)]
struct Asked {
    list: Revision,
    unlinked: bool,
    words: String,
    filter: Filter,
    sort: ResultSort,
    here: Vec<(Uuid, Option<String>)>,
    recent: Vec<Uuid>,
}

#[derive(Default)]
pub struct Found {
    pub rows: Vec<ResultRow>,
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

type Creatures = Arc<Vec<Arc<Creature>>>;
type FileList = Vec<(DuplicateCopy, String, Option<String>)>;

/// Files that share one identity, and the button that gives each its own.
#[derive(Clone)]
pub struct DuplicateRepair {
    pub warning: String,
    pub files: FileList,
}

pub struct UnusedCreature {
    pub name: String,
    pub package: Uuid,
    pub entry: Uuid,
    pub words: String,
}

#[derive(Default)]
pub(super) struct Finder {
    asked: Option<Asked>,
    found: Arc<Found>,
    choices: Memo<(Revision, Revision), Arc<content::creature_filter::Choices>>,
    unlinked: Revised<bool>,
    replacing: Option<(Revision, String, Creatures)>,
    repairs: Option<(u64, String, Arc<Vec<DuplicateRepair>>)>,
    groups: Memo<Revision, NameList>,
}

fn starting_words(after: crate::difficulty::Difficulty) -> String {
    match after.rating {
        _ if after.unknown > 0 => "XP not known".into(),
        Some(rating) => rating.form(),
        None => crate::difficulty::xp_words(after.xp),
    }
}

impl Snapshot {
    fn shelf(&self) -> &Shelf {
        self.finder.get_or_init(|| shelf(&self.creatures))
    }

    /// The creatures that these words and facts find, best first.
    fn ranked(&self, typed: &str, filter: &Filter) -> Vec<(Rank, &Arc<Creature>)> {
        let words = asked::Asked::read(typed);
        let (named, by_rank) = (words.facts.clone(), words.has_words());
        let asks = by_rank || named.names_facts() || !filter.is_empty();
        let found = asks.then(|| self.shelf().by_line(words, filter, true));
        let Some(found) = found.flatten() else {
            let all = self.creatures.iter();
            return all.map(|creature| (Rank::typed(0), creature)).collect();
        };
        let found = found.into_iter();
        let found = found.map(|(rank, at)| (rank, &self.creatures[at as usize]));
        let mut found: Vec<_> = found
            .filter(|(_, creature)| {
                let facets = creature.facets.as_ref();
                named.accepts_facts(facets)
                    && (filter.is_empty() || facets.is_some_and(|facets| filter.matches(facets)))
            })
            .collect();
        if by_rank {
            // `3 goblin` more often means the warriors than their boss: of names that match equally
            // well, the weaker creature comes first.
            let strength = |rank: &Rank, creature: &Creature| match rank.is_in_name() {
                true => creature.cr.unwrap_or(f64::INFINITY),
                false => 0.0,
            };
            found.sort_by(|(rank, a), (other, b)| {
                let order = (rank, a.origin).cmp(&(other, b.origin));
                order.then_with(|| strength(rank, a).total_cmp(&strength(other, b)))
            });
        }
        found
    }

    fn search(&self, asked: &Asked, rows: &[Row]) -> Found {
        // Only `Fits the party` has no low end, and a creature with no rating is not too strong.
        let mut filter = asked.filter.clone();
        let most = match filter.challenge {
            (None, Some(most)) => {
                filter.challenge = (None, None);
                most
            }
            _ => f64::INFINITY,
        };
        let ranked = |words: &str| {
            let mut found = self.ranked(words, &filter);
            found.retain(|(_, creature)| creature.cr.is_none_or(|cr| cr <= most));
            found
        };
        let mut found = ranked(&asked.words);
        // A name that starts with the number has first say.
        let first = |words: &str| words.split_whitespace().next().map(str::to_owned);
        let number = first(&asked.words);
        let named = |(_, c): &(Rank, &Arc<Creature>)| first(&c.lower) == number;
        let counted = counted(&asked.words).filter(|_| !found.iter().any(named));
        let words = counted.map_or(asked.words.as_str(), |(_, rest)| rest);
        if counted.is_some() {
            found = ranked(words);
        }
        let mut ranked = found;
        ranked.retain(|(_, creature)| {
            !(asked.unlinked && creature.linked)
                && (!asked.words.is_empty() || !creature.party || !creature.in_rows(rows, self))
        });
        let cr = |creature: &Creature| creature.cr.unwrap_or(f64::INFINITY);
        let seen = |creature: &Creature| {
            let place = asked.recent.iter().position(|id| *id == creature.id);
            place.unwrap_or(asked.recent.len())
        };
        // A book entry with no rating, such as an avatar, joins no usual fight.
        let unrated =
            |creature: &Creature| creature.cr.is_none() && creature.origin == Origin::Book;
        ranked.sort_by(|(rank, a), (other, b)| {
            rank.typo.cmp(&other.typo).then_with(|| match asked.sort {
                ResultSort::Name => rank.cmp(other).then(unrated(a).cmp(&unrated(b))),
                ResultSort::Cr => cr(a).total_cmp(&cr(b)),
                ResultSort::Recent => seen(a).cmp(&seen(b)),
            })
        });
        let close_names = ranked.first().is_some_and(|(rank, _)| rank.typo);
        let row = |(_, creature): &(Rank, &Arc<Creature>)| ResultRow {
            creature: Arc::clone(creature),
            in_roster: creature.in_rows(rows, self),
        };
        let rows: Vec<_> = ranked.iter().map(row).collect();
        Found {
            unavailable: rows.iter().any(|row| row.unavailable.is_some()),
            rows,
            close_names,
            count: counted.map(|(count, _)| count),
            words: words.to_owned(),
        }
    }

    /// The creatures that can take the place of a missing one.
    fn replacements(&self, words: &str) -> Vec<Arc<Creature>> {
        let found = self.ranked(words, &Filter::default()).into_iter();
        let found = found.filter(|(rank, creature)| !rank.typo && !creature.linked);
        found.map(|(_, creature)| Arc::clone(creature)).collect()
    }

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

impl Encounters {
    pub fn results(&mut self, roster: Roster, filter: &Filter) -> Arc<Found> {
        let table = self.add_table(roster);
        let (Some(snapshot), Some(table)) = (&self.snapshot, table) else {
            return Arc::default();
        };
        let rows: &[Row] = match table {
            Table::Roster => self.rows(table),
            Table::Group(_) => &[],
        };
        // Only a creature that joins once changes what the search offers.
        let once = |row: &Row| {
            let id = row.id_in(&snapshot.catalogue)?;
            let name = row.overrides.get("name").and_then(Value::as_str);
            let npc = snapshot.npc_name(id, name).map(str::to_owned);
            (npc.is_some() || snapshot.creature(id)?.linked).then_some((id, npc))
        };
        let recent = self.sort == ResultSort::Recent;
        let asked = Asked {
            list: snapshot.revision,
            unlinked: table != Table::Roster,
            words: self.search.trim().to_lowercase(),
            filter: filter.clone(),
            sort: self.sort,
            here: rows.iter().filter_map(once).collect(),
            recent: if recent {
                self.recent.clone()
            } else {
                Vec::new()
            },
        };
        if self.finder.asked.as_ref() != Some(&asked) {
            let found = snapshot.search(&asked, rows);
            self.finder.found = Arc::new(found);
            self.finder.asked = Some(asked);
        }
        Arc::clone(&self.finder.found)
    }

    pub fn filter_choices(&mut self, roster: Roster) -> Arc<content::creature_filter::Choices> {
        let unlinked = self.add_table(roster) != Some(Table::Roster);
        let Some(snapshot) = &self.snapshot else {
            return Arc::default();
        };
        self.finder.unlinked.set(unlinked);
        let key = (snapshot.revision, self.finder.unlinked.revision());
        let choices = self.finder.choices.get_or(key, || {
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
        let groups = draft.groups.iter().enumerate();
        groups
            .map(|(at, group)| {
                let same =
                    |other: &&Doc<Team>| links::fold(other.title()) == links::fold(group.title());
                let label = match group.title() {
                    "" => format!("Group {}", at + 1),
                    name if draft.groups.iter().filter(same).count() > 1 => {
                        format!("Group {} · {name}", at + 1)
                    }
                    name => name.to_owned(),
                };
                (group.id, label, draft.add_to == Some(group.id))
            })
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
            let Some(entry) = row.entry(&snapshot.catalogue) else {
                return false;
            };
            entry.id == creature.stat_id()
                && snapshot.npc_name_for(entry, &row.overrides)
                    == creature.stat.map(|_| creature.name.as_str())
        });
        let place = if table == Table::Roster {
            "roster"
        } else {
            "group"
        };
        (rows.map(Row::number).sum(), place)
    }

    pub fn row_stat(&self, key: &str) -> Option<Uuid> {
        self.row(key)?.id_in(&self.snapshot.as_ref()?.catalogue)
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

    pub fn add_dropped(&mut self, roster: Roster, file: &EntryFile) -> bool {
        match self.drop_adds(roster, file) {
            Ok(id) => {
                self.add_creature(roster, id, false);
                true
            }
            Err(why) => {
                self.open.row_acts.refuse(why);
                false
            }
        }
    }

    /// Where a drop goes, for the words beside the pointer.
    pub fn drop_destination(&self, roster: Roster) -> Option<(Uuid, String)> {
        Some(match self.add_table(roster)? {
            Table::Roster => (self.open.draft.as_ref()?.id, "roster".into()),
            Table::Group(id) if roster == Roster::Encounter => {
                let named = self
                    .add_destinations()
                    .into_iter()
                    .find(|(group, ..)| *group == id);
                (id, named?.1)
            }
            Table::Group(id) => match self.group(id)?.title() {
                "" => (id, "group".into()),
                name => (id, name.to_owned()),
            },
        })
    }

    // The party.

    /// `None` when all of the party is in the roster, else why the button is not ready.
    pub fn add_party_blocked(&self) -> Option<Option<&'static str>> {
        let snapshot = self.snapshot.as_ref()?;
        let party = snapshot.run_party();
        if party.is_empty() {
            return Some(Some(
                "No saved party copies yet. Connect to D&D Beyond in Settings.",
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
        let here = |id| {
            rows.iter()
                .any(|row| row.id_in(&snapshot.catalogue) == Some(id))
        };
        let party = snapshot.run_party().iter();
        party
            .filter(|member| member.lower.contains(&words))
            .filter_map(|member| snapshot.creature(member.entry.id))
            .map(|creature| ResultRow {
                creature: Arc::clone(creature),
                in_roster: here(creature.id),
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
        let words = words.trim().to_lowercase();
        let kept = self.finder.replacing.take();
        let kept = kept.filter(|(list, old, _)| *list == snapshot.revision && *old == words);
        let (.., all) = self.finder.replacing.insert(kept.unwrap_or_else(|| {
            let found = Arc::new(snapshot.replacements(&words));
            (snapshot.revision, words, found)
        }));
        let start = if start < all.len() { start } else { 0 };
        let page = all.iter().skip(start).take(size);
        let rows = page.map(|creature| ResultRow {
            creature: Arc::clone(creature),
            in_roster: false,
        });
        (rows.collect(), start, all.len())
    }

    /// How many rows lost the same creature.
    pub fn missing_rows(&self, key: &str) -> usize {
        let (Some(table), Some(row)) = (self.table_of(key), self.row(key)) else {
            return 0;
        };
        let rows = self.rows(table).iter();
        rows.filter(|other| other.creature == row.creature).count()
    }

    // Saved groups.

    pub fn find_groups(&mut self, words: &str) -> Vec<Arc<RunGroup>> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let groups: Vec<_> = snapshot.groups.of(None).collect();
        let names = self.finder.groups.get_or(snapshot.revision, || {
            NameList::new(groups.iter().map(|group| group.name.as_str()))
        });
        let shown = names.holding(&words.trim().to_lowercase());
        let rows = (0..shown.len()).filter_map(|row| groups.get(shown.at(row)?));
        rows.map(|group| Arc::clone(group)).collect()
    }

    /// What the encounter becomes with this group, and the sides that turn.
    pub fn group_after(&self, group: &RunGroup) -> String {
        let mut words = group.heading();
        let (Some(draft), Some(snapshot)) = (&self.open.draft, &self.snapshot) else {
            return words;
        };
        if group.problem.is_some() {
            return words;
        }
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
            .map(|(package, entry, name, owner)| UnusedCreature {
                package: *package,
                name: name.clone(),
                entry: *entry,
                words: format!("{name} is in {owner}, which this campaign does not use."),
            })
            .collect()
    }

    /// Choose a creature of another package for this campaign.
    pub fn choose_entry(&mut self, campaigns: &Campaigns, package: Uuid, entry: Uuid, name: &str) {
        let Some(active) = &self.active else { return };
        match campaigns.choose_in_campaign(active.id, package, Some(entry)) {
            Ok(write) => {
                let words = format!("{name} is now chosen for this campaign.");
                let undo = format!("Undo choose {name}");
                self.acts
                    .done(format!("choice:{entry}"), words, undo, move |world| {
                        write.undo()?;
                        world.read_after_write();
                        Ok(())
                    });
                self.read_after_write();
            }
            Err(error) => self.fail(error),
        }
    }

    pub fn duplicate_repairs(&mut self, ctx: &StateContext) -> Arc<Vec<DuplicateRepair>> {
        let index = ctx.get(crate::requests::LINK_INDEX);
        let Some(index) = index.filter(|index| index.campaign.is_some()) else {
            return Arc::default();
        };
        let words = self.search.trim().to_lowercase();
        let kept = self.finder.repairs.take();
        let kept = kept.filter(|(load, old, _)| *load == index.generation() && *old == words);
        let (.., repairs) = self.finder.repairs.insert(kept.unwrap_or_else(|| {
            let found = Arc::new(duplicate_repairs(&index, &words));
            (index.generation(), words, found)
        }));
        Arc::clone(repairs)
    }

    /// Give the note of one of two files with the same identity an identity of its own.
    pub fn separate_copy(&mut self, copy: &DuplicateCopy) {
        let Some(active) = self.active.clone() else {
            return;
        };
        let (texts, path) = (self.world_texts.clone(), copy.path().to_owned());
        let made = crate::world::new_identity(&texts, &active, copy);
        let (change, id) = match made {
            Ok(made) => made,
            Err(error) => return self.fail(error),
        };
        self.asks.push(Ask::ReadFiles);
        self.acts.done(
            format!("identity:{id}"),
            change.word.clone(),
            format!("Undo separate {path}"),
            move |world| {
                change.undo(&texts, &active)?;
                world.asks.push(Ask::ReadFiles);
                world.read_after_write();
                Ok(())
            },
        );
        self.read_after_write();
    }
}

fn duplicate_repairs(index: &ContentIndex, words: &str) -> Vec<DuplicateRepair> {
    let mut seen = BTreeSet::new();
    let mut repairs = Vec::new();
    for item in &index.items {
        let entry = &item.entry;
        let fights = || entry.kind == "world" && crate::world::fights(entry);
        if !entry.name.to_lowercase().contains(words) || !(entry.kind == "creature" || fights()) {
            continue;
        }
        let Some(copies) = index.duplicate_copies(item) else {
            continue;
        };
        if !seen.insert(copies.first().map(|copy| copy.path())) {
            continue;
        }
        let encounters = index.items.iter().filter(|other| {
            other.entry.kind == "encounter"
                && crate::library::encounter_uses_entry(&other.entry, entry)
        });
        let users: Vec<_> = encounters.map(|other| other.entry.name.clone()).collect();
        let noun = IdentityNoun::of(entry).word();
        let file = |copy: &DuplicateCopy| {
            let path = copy.path();
            path.rsplit('/').next().unwrap_or(path).to_owned()
        };
        let files = copies.iter().enumerate().map(|(at, copy)| {
            let kept = copies.iter().find(|other| *other != copy);
            let help = kept
                .filter(|_| !users.is_empty())
                .map(|kept| crate::world::duplicate_consequence(&users, &file(kept), at == 0));
            let label = format!("Make {} a separate {noun}", file(copy));
            (copy.clone(), label, help)
        });
        repairs.push(DuplicateRepair {
            warning: format!("These two files claim to be the same {noun}."),
            files: files.collect(),
        });
    }
    repairs
}
