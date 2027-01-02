//! A loot list, one line per row.

use crate::roll_table::Table;
use crate::state_context::{Slot, StateContext};
use splat::content::links::Inside;
use splat::content::loot::{Loot, MAX_ROLLS};
use std::sync::Arc;

pub use splat_campaign::loot::{Item, Sources};

use crate::matching::{
    NameList, SearchIndex, Shown,
    asked::Asked,
    shelf::{RoaringBitmap, Shelf},
};
use splat_content::content::creature_filter::{
    Choices, FactIndex, Filter, change_choices, choices,
};
use splat_content::dice::Random;
use std::collections::HashMap;

/// A table on its way to results that the DM can take.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Roll {
    pub table: String,
    pub times: u32,
    /// The rejected words of the count.
    pub wrong: Option<String>,
    pub results: Vec<(i64, String)>,
    /// The saved roll that the results replace, and its place.
    pub replace: Option<(usize, String)>,
}

/// The number in a draft, or the exact words that the stepper rejected.
pub fn quantity(typed: &str) -> Option<Result<i64, String>> {
    serde_json::from_str(typed).ok()
}

pub const MOST_TABLES: usize = 4;

pub const NO_SEPARATOR: &str =
    "Use one row for each item. A ; separates items in the roster table.";

pub struct Catalogue {
    generation: u64,
    pub sources: Arc<Sources>,
    items: Arc<Items>,
    tables: NameList,
}

#[derive(Clone)]
struct Items {
    generation: u64,
    choices: Choices,
    /// The same position means the same item in both maps, the search
    /// index and every result group, even when two titles are identical.
    by_name: Arc<HashMap<String, Option<usize>>>,
    by_link: Arc<HashMap<String, usize>>,
    /// A file or folder distinguishes equal names from the same source.
    files: Arc<HashMap<usize, crate::library::FileClue>>,
    shelf: Shelf,
    order: Arc<Vec<usize>>,
}

pub fn catalogue(ctx: &StateContext) -> Option<Arc<Catalogue>> {
    const INDEX: Slot<Arc<Catalogue>> = Slot::new("loot_catalogue");
    let content = ctx.get(crate::requests::LINK_INDEX)?;
    let sources = content.loot_sources();
    let cached = ctx.get(INDEX);
    if let Some(index) = &cached
        && Arc::ptr_eq(&index.sources, &sources)
    {
        return Some(index.clone());
    }
    let index = Arc::new(Catalogue::new(
        sources,
        content.generation(),
        cached.as_deref(),
    ));
    ctx.set(INDEX, index.clone());
    Some(index)
}

fn folded(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('’', "'")
}

fn without_price(name: &str) -> Option<&str> {
    let (title, price) = name.strip_suffix(')')?.rsplit_once(" (")?;
    let (amount, unit) = price.split_once(' ')?;
    (matches!(unit, "gp" | "sp" | "cp" | "pp" | "ep")
        && amount.replace(',', "").parse::<u64>().is_ok())
    .then_some(title)
}

impl Items {
    fn words(item: &Item, add: &mut dyn FnMut(&str)) {
        add(&item.lower);
        for text in item.facts.texts() {
            add(&text.to_lowercase());
        }
    }

    fn new(items: &splat_campaign::loot::ItemList, generation: u64) -> Self {
        let items: Vec<_> = items.iter().collect();
        let mut order: Vec<_> = (0..items.len()).collect();
        order.sort_by_key(|&i| &items[i].lower);
        let mut by_name = HashMap::new();
        let mut by_link = HashMap::new();
        let mut aliases = HashMap::new();
        for (slot, &i) in order.iter().enumerate() {
            let item = items[i];
            let name = folded(&item.name);
            if let Some(title) = without_price(&name) {
                aliases
                    .entry(title.to_owned())
                    .and_modify(|hit| *hit = None)
                    .or_insert(Some(slot));
            }
            by_name
                .entry(name)
                .and_modify(|hit| *hit = None)
                .or_insert(Some(slot));
            by_link.insert(item.link.clone(), slot);
        }
        let mut shared = HashMap::<_, Vec<usize>>::new();
        for (slot, &at) in order.iter().enumerate() {
            let item = items[at];
            let name = folded(&item.name);
            if by_name[&name].is_none() {
                shared.entry((name, &item.source)).or_default().push(slot);
            }
        }
        let mut files = HashMap::new();
        for slots in shared.into_values().filter(|group| group.len() > 1) {
            let paths: Vec<_> = slots
                .iter()
                .map(|&slot| items[order[slot]].path.as_str())
                .collect();
            files.extend(
                slots
                    .into_iter()
                    .zip(crate::library::FileClue::for_paths(&paths)),
            );
        }
        for (title, hit) in aliases {
            by_name.entry(title).or_insert(hit);
        }
        Self {
            generation,
            by_name: Arc::new(by_name),
            by_link: Arc::new(by_link),
            files: Arc::new(files),
            shelf: Shelf {
                lines: SearchIndex::for_lines(order.len(), |slot, add| {
                    Self::words(items[order[slot]], add);
                }),
                facts: FactIndex::new(
                    order
                        .iter()
                        .enumerate()
                        .map(|(slot, &i)| (slot as u32, &items[i].facts)),
                ),
            },
            choices: choices(items.iter().map(|item| &item.facts)),
            order: Arc::new(order),
        }
    }

    fn follow(before: &Catalogue, sources: &Sources, generation: u64) -> Option<Arc<Self>> {
        let old = &before.sources.items;
        let mut items = before.items.clone();
        if Arc::ptr_eq(old, &sources.items) {
            return Some(items);
        }
        let Some(changed) = old.changes(&sources.items) else {
            // A reload after saving an encounter can give the same choices in
            // a new allocation. Keep the keyboard mark in that case too.
            return (old == &sources.items).then_some(items);
        };
        for (previous, new) in changed {
            let slot = *items.by_link.get(&new.link)?;
            let next = Arc::make_mut(&mut items);
            next.generation = generation;
            if previous.facts != new.facts {
                let old = Some(&previous.facts);
                let facts = Some(&new.facts);
                next.shelf.lines.replace(slot, |add| Self::words(new, add));
                next.shelf.facts.apply(slot as u32, old, facts);
                change_choices(&mut next.choices, old, facts);
            }
        }
        Some(items)
    }
}

impl Catalogue {
    fn new(sources: Arc<Sources>, generation: u64, before: Option<&Self>) -> Self {
        let items = before
            .and_then(|old| Items::follow(old, &sources, generation))
            .unwrap_or_else(|| Arc::new(Items::new(&sources.items, generation)));
        let tables = before
            .filter(|old| old.sources.tables.shares_choices(&sources.tables))
            .map(|old| old.tables.clone())
            .unwrap_or_else(|| {
                // Keep key order for suggestions and paging. A single-line query
                // can match either the visible name or the key, never across them.
                let names: Vec<_> = sources
                    .tables
                    .iter()
                    .map(|table| format!("{}\n{}", table.name(), table.key))
                    .collect();
                NameList::new(names.iter().map(String::as_str))
            });
        Self {
            generation,
            sources,
            items,
            tables,
        }
    }

    pub fn choices(&self) -> &Choices {
        &self.items.choices
    }

    /// A filter can hide the other item. Keep the same name even then, and after Add.
    pub fn file(&self, item: &Item) -> Option<&crate::library::FileClue> {
        let slot = self.items.by_link.get(&item.link)?;
        self.items.files.get(slot)
    }

    pub fn place(&self, item: &Item) -> Option<String> {
        if self.items.by_name.get(&folded(&item.name))?.is_some() {
            return None;
        }
        Some(match self.file(item) {
            Some(file) => format!("{} · {file}", item.source),
            None => item.source.clone(),
        })
    }

    pub fn item(&self, line: &str) -> Option<&Item> {
        let uncounted;
        let line = if line.contains("× ") {
            uncounted = Reward::parse(line).line(1);
            &uncounted
        } else {
            line
        };
        let slot = self.items.by_link.get(line).copied().or_else(|| {
            if shown(line).is_some() {
                return None;
            }
            *self.items.by_name.get(&folded(line))?
        })?;
        self.at(slot)
    }

    fn at(&self, slot: usize) -> Option<&Item> {
        self.items
            .order
            .get(slot)
            .map(|&at| &self.sources.items[at])
    }

    fn find_items(&self, typed: &str, filter: &Filter) -> Arc<ItemRows> {
        let asked = Asked::read(typed);
        let of = self.items.shelf.facts.matching(filter, &asked.facts);
        let groups = if asked.has_words() {
            // The item picker does not offer spelling corrections.
            let answer = self.items.shelf.look(asked, &(), of.as_ref());
            self.items
                .shelf
                .ranks(&answer, answer.typed.clone(), &RoaringBitmap::new())
                .into_values()
                .map(Shown::from)
                .collect()
        } else {
            vec![Shown::from(of.unwrap_or_else(|| {
                let mut all = RoaringBitmap::new();
                all.insert_range(0..self.items.order.len() as u32);
                all
            }))]
        };
        Arc::new(ItemRows(groups))
    }
}

/// A rank holds the matching places in the catalogue’s name order.
/// The same groups answer the count, a row and the place of a keyboard ID.
#[derive(Default)]
pub struct ItemRows(Vec<Shown>);

impl ItemRows {
    pub fn len(&self) -> usize {
        self.0.iter().map(Shown::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get<'a>(&self, catalog: &'a Catalogue, mut row: usize) -> Option<&'a Item> {
        for group in &self.0 {
            let len = group.len();
            if row < len {
                let slot = group.at(row)?;
                #[cfg(any(test, feature = "test-support"))]
                crate::content::work::entry_work(crate::content::work::EntryWork::SearchRow);
                return catalog.at(slot);
            }
            row -= len;
        }
        None
    }

    pub fn row_of(&self, catalog: &Catalogue, link: &str) -> Option<usize> {
        let slot = *catalog.items.by_link.get(link)?;
        let mut before = 0;
        for group in &self.0 {
            if let Some(row) = group.row_of(slot) {
                return Some(before + row);
            }
            before += group.len();
        }
        None
    }

    pub fn iter<'a>(&'a self, catalog: &'a Catalogue) -> impl Iterator<Item = &'a Item> {
        (0..self.len()).filter_map(move |row| self.get(catalog, row))
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Quick,
    Tables,
    Items,
}

#[derive(Default)]
pub struct Search(std::cell::RefCell<Option<Matches>>);

#[derive(Clone)]
pub struct Matches {
    generation: u64,
    mode: Mode,
    typed: String,
    filter: Filter,
    pub tables: Option<Shown>,
    pub items: Arc<ItemRows>,
}

impl Search {
    pub fn find(&self, catalog: &Catalogue, mode: Mode, typed: &str, filter: &Filter) -> Matches {
        let generation = if mode == Mode::Items {
            catalog.items.generation
        } else {
            catalog.generation
        };
        let mut last = self.0.borrow_mut();
        if let Some(found) = &*last
            && found.generation == generation
            && found.mode == mode
            && found.typed == typed
            && &found.filter == filter
        {
            return found.clone();
        }
        let roll = (mode == Mode::Quick).then(|| roll_input(typed)).flatten();
        let found = Matches {
            generation,
            mode,
            typed: typed.to_owned(),
            filter: filter.clone(),
            tables: (mode != Mode::Items).then(|| {
                let key = roll.map_or(typed, |(_, key)| key);
                catalog.tables.holding(&key.trim().to_lowercase())
            }),
            items: match mode {
                Mode::Items => catalog.find_items(typed, filter),
                Mode::Quick if roll.is_none() => catalog.find_items(typed, &Filter::default()),
                _ => Arc::default(),
            },
        };
        *last = Some(found.clone());
        found
    }
}

pub fn draw(ctx: &StateContext, table: &Table, count: u32) -> Result<Vec<(i64, String)>, String> {
    const DICE: Slot<Random> = Slot::new("loot_preview_dice");
    let mut random = ctx
        .get(DICE)
        .unwrap_or_else(|| Random::seeded(crate::hermetic::now()));
    let roll = table.roll(None)?;
    let results = (0..count)
        .map(|_| {
            let (value, words) = roll.draw(&mut random)?;
            Ok((
                value,
                table
                    .linked_words(value)
                    .map(str::to_owned)
                    .unwrap_or(words),
            ))
        })
        .collect();
    ctx.set(DICE, random);
    results
}

pub const MAX_QTY: u32 = 999_999;

pub fn single_target(line: &str) -> Option<&str> {
    Some(wiki(line)?.target)
}

pub struct Reward<'a> {
    pub count: u32,
    original: &'a str,
    link: Option<Inside<'a>>,
    words: &'a str,
}

impl<'a> Reward<'a> {
    pub fn new(line: &'a str) -> Self {
        let link = wiki(line);
        Self {
            count: 1,
            original: line,
            words: link.map_or(line, |link| link.label.unwrap_or(link.target)),
            link,
        }
    }

    pub fn parse(line: &'a str) -> Self {
        let mut reward = Self::new(line);
        if reward.link.is_none_or(|link| link.label.is_some())
            && let Some((digits, words)) = reward.words.split_once("× ")
            && let Ok(n) = digits.parse::<u32>()
            && (2..=MAX_QTY).contains(&n)
            && !words.is_empty()
        {
            reward.count = n;
            reward.words = words;
        }
        reward
    }

    pub fn line(&self, n: u32) -> String {
        if n == self.count {
            return self.original.to_owned();
        }
        let words = self.words;
        match self.link {
            Some(link) if n != 1 => format!("[[{}{}{n}× {words}]]", link.target, link.bar()),
            Some(link) if link.target == words => {
                format!("[[{}]]", link.target)
            }
            Some(link) => format!("[[{}{}{words}]]", link.target, link.bar()),
            None if n == 1 || words.trim().is_empty() => words.to_owned(),
            None => format!("{n}× {words}"),
        }
    }

    pub fn ledger_label(&self) -> Option<String> {
        (self.count > 1).then(|| format!("{} × {}", self.count, self.words))
    }
}

pub fn missing_in(ctx: &StateContext, loot: &str) -> Vec<String> {
    let Some(index) = ctx.get(crate::requests::LINK_INDEX) else {
        return Vec::new();
    };
    let parts = splat::content::loot::parts(loot);
    index
        .loot_sources()
        .missing(parts.iter().map(String::as_str))
}

pub fn shown(line: &str) -> Option<&str> {
    splat::content::links::shown(line.trim())
}

fn wiki(line: &str) -> Option<Inside<'_>> {
    Inside::whole(line.trim())
}

pub fn plain(line: &str) -> String {
    match Loot::parse(line) {
        Loot::Roll { times: 1, key } => format!("a roll on {key}"),
        Loot::Roll { times, key } => format!("{times} rolls on {key}"),
        Loot::Text(text) => shown(&text).unwrap_or(&text).to_owned(),
    }
}

pub const NO_TABLES: &str =
    "No roll tables yet. In a World note, select Add to roll tables under a table.";

fn roll_input(typed: &str) -> Option<(u32, &str)> {
    fn split(s: &str) -> (&str, &str) {
        s.split_once(char::is_whitespace)
            .map_or((s, ""), |(word, rest)| (word, rest.trim_start()))
    }

    let (verb, rest) = split(typed.trim());
    if !verb.eq_ignore_ascii_case("roll") {
        return None;
    }
    let (word, key) = split(rest);
    let digits = word.strip_suffix(['×', 'x', 'X']).unwrap_or(word);
    let Ok(count) = digits.parse() else {
        return Some((1, rest));
    };
    let (cross, after) = split(key);
    Some((
        count,
        if digits == word && matches!(cross, "×" | "x" | "X") {
            after
        } else {
            key
        },
    ))
}

pub fn typed_times(typed: &str) -> u32 {
    roll_input(typed).map_or(1, |(times, _)| times.clamp(1, MAX_ROLLS))
}

pub fn too_many(typed: &str) -> bool {
    roll_input(typed).is_some_and(|(times, _)| times > MAX_ROLLS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Sources {
        Sources {
            tables: [
                Table {
                    key: "gems".into(),
                    dice: "1d4".into(),
                    path: "Treasure.md".into(),
                    heading: None,
                    per: Default::default(),
                    problem: None,
                    rows: Vec::new(),
                    markup: Vec::new(),
                },
                Table {
                    key: "broken".into(),
                    dice: "1d6".into(),
                    path: "Treasure.md".into(),
                    heading: None,
                    per: Default::default(),
                    problem: Some("1d6 needs a row for 3.".into()),
                    rows: Vec::new(),
                    markup: Vec::new(),
                },
            ]
            .into_iter()
            .collect(),
            items: Arc::new(
                [Item {
                    name: "Potion of Healing".into(),
                    path: "Potion of Healing.md".into(),
                    lower: "potion of healing".into(),
                    link: "[[Potion of Healing]]".into(),
                    detail: "Potion".into(),
                    source: "Book".into(),
                    facts: splat_content::content::creature_filter::Facets::from_values([(
                        splat_content::content::creature_filter::Facet::Rarity,
                        "Common".into(),
                    )]),
                }]
                .into_iter()
                .collect(),
            ),
        }
    }

    #[test]
    fn typed_words_find_tables_and_items_and_roll_finds_tables_only() {
        use splat_content::content::creature_filter::Facet;
        let search = Search::default();
        let mut source = sources();
        let mut other = source.items[0].clone();
        other.link = "[[elsewhere|Potion of Healing]]".into();
        other.path = "elsewhere.md".into();
        other.facts = Default::default();
        source.items = Arc::new(source.items.iter().cloned().chain([other]).collect());
        let catalog = Catalogue::new(Arc::new(source), 1, None);
        let mut filter = Filter::default();
        let hits = search.find(&catalog, Mode::Quick, "po", &filter);
        assert!(hits.tables.unwrap().is_empty());
        assert_eq!(hits.items.len(), 2);
        // Read and sort each item directly to check every rank, tie and exclusion.
        let mut sample = (*catalog.sources).clone();
        // Common prefixes pass the 32-match threshold for ranking in groups.
        let names = [
            "Potion",
            "Moon Potion",
            "Potions",
            "Antipotion",
            "Potion 20",
            "Potion 2",
            "Flask",
            "L’Éclat",
        ];
        let extra = names
            .into_iter()
            .cycle()
            .take(80)
            .enumerate()
            .map(|(i, name)| {
                let mut item = sample.items[0].clone();
                item.name = name.into();
                item.lower = name.to_lowercase();
                item.link = format!("[[Book {i}|{name}]]");
                item.path = format!("Book {i}.md");
                item
            });
        sample.items = Arc::new(sample.items.iter().cloned().chain(extra).collect());
        let check = Catalogue::new(Arc::new(sample), 2, None);
        let items = &check.sources.items;
        let direct = Shelf {
            lines: SearchIndex::new(items.len(), |at, add| {
                add(&items[at].lower);
                for text in items[at].facts.texts() {
                    add(&text.to_lowercase());
                }
            }),
            facts: FactIndex::default(),
        };
        let mut common = Filter::default();
        common.toggle(Facet::Rarity, "Common");
        for selected in [&filter, &common] {
            for words in [
                "",
                "p",
                "po",
                "potion",
                "potion 2",
                "potions",
                "moon potion",
                "potoon",
                "common",
                "rarity:com",
                "rarity:rare po",
                "éclat",
            ] {
                let asked = Asked::read(words);
                let facts = asked.facts.clone();
                let answer = asked.has_words().then(|| direct.search(asked, &()));
                let mut expected = Vec::new();
                for (at, item) in items.iter().enumerate() {
                    if !selected.matches(&item.facts) || !facts.matches_facts(&item.facts) {
                        continue;
                    }
                    let rank = match answer.as_ref() {
                        None => crate::matching::Rank::typed(0),
                        Some(answer) if answer.typed.contains(at as u32) => {
                            direct.rank(answer, at as u32, false)
                        }
                        _ => continue,
                    };
                    expected.push((rank, &item.lower, &item.link));
                }
                expected.sort_by_key(|&(rank, name, _)| (rank, name));
                let expected = expected.into_iter().map(|(_, _, link)| link);
                let found = search.find(&check, Mode::Items, words, selected).items;
                let actual = found.iter(&check).map(|item| &item.link);
                assert!(actual.eq(expected), "{words} with {selected:?}");
            }
        }
        assert!(
            catalog.item("Potion of Healing").is_none(),
            "duplicate names must stay plain"
        );
        filter.toggle(Facet::Rarity, "Common");
        let filtered = search.find(&catalog, Mode::Items, "po", &filter);
        assert!(
            filtered
                .items
                .iter(&catalog)
                .eq([&catalog.sources.items[0]]),
            "only a matching rarity qualifies"
        );
        crate::matching::POSTINGS_READ.set(0);
        let again = search.find(&catalog, Mode::Items, "po", &filter);
        assert!(Arc::ptr_eq(&again.items, &filtered.items));
        assert_eq!(crate::matching::POSTINGS_READ.get(), 0, "reuse the search");
        assert_eq!(
            catalog
                .item("[[elsewhere|Potion of Healing]]")
                .unwrap()
                .source,
            "Book"
        );
        let hits = search.find(&catalog, Mode::Quick, "Roll 2× ge", &filter);
        assert_eq!(
            catalog.sources.tables[hits.tables.unwrap().at(0).unwrap()].key,
            "gems"
        );
        assert!(hits.items.is_empty());
        assert_eq!(
            search
                .find(&catalog, Mode::Quick, "roll", &filter)
                .tables
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn a_table_edit_keeps_the_item_search() {
        use crate::lookup::ContentIndex;
        use crate::persistence::Campaign;
        use splat_campaign::file_batch::outside;
        use splat_content::content::creature_filter::FACT_NOTES;
        use splat_content::matching::NAMES_TESTED;

        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(uuid::Uuid::new_v4(), "Table", dir.path());
        let path = "Notes/Gem prices.md";
        let good = "<!-- splat:rolls key=gems dice=1d2 -->\n\n| d2 | Gem |\n|---|---|\n| 1 | Ruby |\n| 2 | Opal |\n";
        outside::create(dir.path().join(path), good).unwrap();
        let make = |path: &str, name: &str| {
            let fields = format!(
                "splat_id: {}\nsplat_kind: item\nsplat_name: {name}\nsplat_item: {{category: wondrous_item, rarity: rare}}\n",
                uuid::Uuid::new_v4()
            );
            let text = splat::content::formats::fixture(path, &fields, "").unwrap();
            outside::create(dir.path().join(path), &text).unwrap();
            text
        };
        let stone = "Items/Sunstone.md";
        let text = make(stone, "Sunstone");
        let moon = "Items/Moonstone.md";
        let moon_text = make(moon, "Moonstone");
        make("Items/Starstone.md", "Starstone");
        let ctx = StateContext::new();
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        ctx.set(crate::requests::LINK_INDEX, index.clone());
        let before = catalogue(&ctx).unwrap();
        let search = Search::default();
        let find = |catalog: &Catalogue| {
            search
                .find(catalog, Mode::Items, "Sunstone", &Filter::default())
                .items
        };
        let rows = find(&before);
        assert_eq!(rows.get(&before, 0).unwrap().name, "Sunstone");
        outside::create(dir.path().join(path), good.replace("Opal", "Amber")).unwrap();
        let after = index.followed(&[path.to_owned()].into()).unwrap();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(after));
        let start = FACT_NOTES.get();
        let names = NAMES_TESTED.get();
        let now = catalogue(&ctx).unwrap();
        let indexed = FACT_NOTES.get() - start;
        assert_eq!(
            now.sources.table("gems").unwrap().linked_words(2),
            Some("Amber")
        );
        assert_eq!(
            before.sources.table("gems").unwrap().linked_words(2),
            Some("Opal")
        );
        eprintln!(
            "item rows indexed on a table edit: {indexed} of {}",
            now.sources.items.len()
        );
        assert_eq!(indexed, 0, "a roll table cannot change item facts");
        assert_eq!(NAMES_TESTED.get(), names, "the table key stayed the same");
        assert!(Arc::ptr_eq(&rows, &find(&now)));

        // A file notification for unchanged words keeps the open picker's mark.
        let current = ctx.get(crate::requests::LINK_INDEX).unwrap();
        let same = current.followed(&[stone.to_owned()].into()).unwrap();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(same.clone()));
        let unchanged = catalogue(&ctx).unwrap();
        assert!(Arc::ptr_eq(&rows, &find(&unchanged)));

        // Two saves can land before the picker asks again. Both must change its counts.
        let mut changed = same;
        for (path, original) in [(stone, text), (moon, moon_text)] {
            let revised = original.replace("| Rarity | Rare |", "| Rarity | Uncommon |");
            assert_ne!(original, revised);
            outside::create(dir.path().join(path), revised).unwrap();
            changed = changed.followed(&[path.to_owned()].into()).unwrap();
        }
        ctx.set(crate::requests::LINK_INDEX, Arc::new(changed));
        let start = FACT_NOTES.get();
        let current = catalogue(&ctx).unwrap();
        let made = FACT_NOTES.get() - start;
        let fresh = Catalogue::new(
            ContentIndex::load(&[], Some(&campaign))
                .unwrap()
                .loot_sources(),
            current.generation,
            None,
        );
        assert_eq!(current.sources, fresh.sources);
        assert_eq!(current.choices(), fresh.choices());
        assert_ne!(current.choices(), unchanged.choices());
        for name in ["Sunstone", "Moonstone"] {
            let item = current.item(name).unwrap();
            assert_ne!(item.facts, unchanged.item(name).unwrap().facts);
            assert_eq!(current.item(&item.link), Some(item));
            let found = Search::default().find(
                &current,
                Mode::Items,
                &format!("rarity:uncommon {name}"),
                &Filter::default(),
            );
            assert!(found.items.iter(&current).eq([item]));
        }
        let named = |catalogue: &Catalogue| {
            let found =
                Search::default().find(catalogue, Mode::Quick, "uncommon", &Filter::default());
            let mut names: Vec<_> = found
                .items
                .iter(catalogue)
                .map(|item| item.name.clone())
                .collect();
            names.sort();
            names
        };
        assert_eq!(named(&current), ["Moonstone", "Sunstone"]);
        assert!(named(&unchanged).is_empty());
        let star = unchanged.item("Starstone").unwrap();
        assert_eq!(current.item(&star.link), Some(star));
        assert_eq!(made, 2, "only two item facts changed between requests");

        // Keep the key and the open search while the heading changes.
        let tables = |catalog: &Catalogue, mode, words: &str| {
            search
                .find(catalog, mode, words, &Filter::default())
                .tables
                .unwrap()
        };
        assert!(tables(&current, Mode::Tables, "Jewels").is_empty());
        let index = ctx.get(crate::requests::LINK_INDEX).unwrap();
        outside::create(dir.path().join(path), format!("## Jewels\n\n{good}")).unwrap();
        let renamed = index.followed(&[path.to_owned()].into()).unwrap();
        ctx.set(crate::requests::LINK_INDEX, Arc::new(renamed));
        let renamed = catalogue(&ctx).unwrap();
        assert_eq!(tables(&renamed, Mode::Tables, "Jewels").len(), 1);
        assert_eq!(tables(&renamed, Mode::Quick, "jewel").len(), 1);
        assert!(tables(&renamed, Mode::Tables, "Gem prices").is_empty());
        assert_eq!(tables(&renamed, Mode::Quick, "Roll 2× gems").len(), 1);
        assert_eq!(tables(&current, Mode::Tables, "Gem prices").len(), 1);
    }

    #[test]
    fn a_page_of_loot_reads_only_its_own_items() {
        use crate::content::work::{EntryWork, entry_work_done};
        use crate::matching::POSTINGS_READ;
        use splat_content::content::creature_filter::{FACT_NOTES, FACT_VISITS, Facet};
        let mut rarity = Filter::default();
        rarity.toggle(Facet::Rarity, "Common");
        let search = Search::default();
        let mut work = Vec::new();
        let mut rebuilt = Vec::new();
        for size in [25_000, 100_000] {
            let mut source = sources();
            let potion = &source.items[0];
            let items = (0..size).rev().map(|place| {
                // Equal titles use source order. Different files keep different keys.
                let mut item = potion.clone();
                item.name = format!("Potion {:05}", place / 2);
                item.lower = item.name.to_lowercase();
                item.link = format!("[[Book {place}|{}]]", item.name);
                item.path = format!("Book {place}.md");
                if place % 2 == 0 {
                    item.facts = Default::default();
                }
                item
            });
            source.items = Arc::new(items.collect());
            let catalog = Catalogue::new(Arc::new(source), size as u64, None);
            for (mode, words, count) in [
                (Mode::Quick, "p", size),
                (Mode::Quick, "po", size),
                (Mode::Quick, "potion", size),
                (Mode::Items, "p", size / 2),
                (Mode::Items, "po", size / 2),
                (Mode::Items, "potion", size / 2),
                (Mode::Items, "rarity:com po", size / 2),
                (Mode::Items, "", size / 2),
            ] {
                POSTINGS_READ.set(0);
                FACT_VISITS.set(0);
                let before = entry_work_done();
                let rows = search.find(&catalog, mode, words, &rarity).items;
                assert_eq!(rows.len(), count, "{words} at {size}");
                for row in [0, 1, count / 2, count - 1] {
                    let place = if mode == Mode::Quick {
                        row ^ 1
                    } else {
                        row * 2 + 1
                    };
                    let expected = &catalog.sources.items[size - place - 1];
                    let item = rows.get(&catalog, row).unwrap();
                    assert_eq!(item.link, expected.link);
                    assert_eq!(
                        catalog.file(item).map(crate::library::FileClue::full),
                        Some(format!("Book {place}.md").as_str())
                    );
                    assert_eq!(catalog.item(&item.link), Some(expected));
                    assert_eq!(rows.row_of(&catalog, &expected.link), Some(row));
                }
                let cost =
                    |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
                work.push((
                    cost(EntryWork::Rank),
                    cost(EntryWork::SearchRow),
                    POSTINGS_READ.get(),
                    FACT_VISITS.get(),
                ));
            }
            let tables = search.find(&catalog, Mode::Tables, "gems", &rarity);
            assert_eq!(tables.tables.unwrap().len(), 1);
            let mut changed = (*catalog.sources).clone();
            changed.tables = Default::default();
            let start = FACT_NOTES.get();
            let after = Catalogue::new(Arc::new(changed), size as u64 + 1, Some(&catalog));
            rebuilt.push(FACT_NOTES.get() - start);
            let tables = search.find(&after, Mode::Tables, "gems", &rarity);
            assert!(tables.tables.unwrap().is_empty());
            assert_eq!(
                after.item(&catalog.sources.items[0].link),
                Some(&catalog.sources.items[0])
            );
        }
        eprintln!(
            "item rows indexed after removing the tables at 25,000 and 100,000 items: {rebuilt:?}"
        );
        assert_eq!(rebuilt, [0, 0]);
        assert!(
            work.iter().all(|&(ranks, rows, visits, facts)| ranks <= 32
                && rows <= 4
                && visits <= 32
                && facts == 0),
            "ranks, rows, visits and facts for four loot choices at 25,000 and 100,000: {work:?}"
        );
    }

    #[test]
    fn each_picker_searches_only_its_own_sources() {
        let search = Search::default();
        let mut source = sources();
        let mut silk = source.items[0].clone();
        silk.name = "Roll of silk".into();
        silk.lower = silk.name.to_lowercase();
        source.items = Arc::new([silk].into_iter().collect());
        let catalog = Catalogue::new(Arc::new(source), 1, None);
        let filter = Filter::default();
        let hits = search.find(&catalog, Mode::Quick, "Roll of silk", &filter);
        assert!(
            hits.items.is_empty(),
            "Roll in the quick field asks for tables"
        );
        let items = search.find(&catalog, Mode::Items, "Roll of silk", &filter);
        let tables = search.find(&catalog, Mode::Tables, "silk", &filter);
        assert!(
            items.items.iter(&catalog).eq([&catalog.sources.items[0]]) && tables.items.is_empty(),
            "Add item finds Roll of silk and Generate skips items"
        );
    }

    #[test]
    fn a_key_with_no_table_or_a_bad_table_cannot_roll() {
        let sources = sources();
        assert_eq!(
            sources.missing([
                "Roll gems",
                "Roll 2× coins",
                "Roll broken",
                "30 gp",
                "Roll coins"
            ]),
            ["coins", "broken"]
        );
    }

    #[test]
    fn the_first_table_with_a_key_decides_it_and_a_bad_one_says_why() {
        let good = "<!-- splat:rolls key=gems dice=1d2 -->\n\n| d2 | Gem |\n|---|---|\n| 1 | Ruby |\n| 2 | Opal |\n";
        let bad = good.replace("| 2 | Opal |\n", "");
        let sources = Sources {
            tables: Sources::tables_from([("A.md", good), ("B.md", bad.as_str())]),
            items: Default::default(),
        };
        let roll = sources.roll("gems").unwrap();
        assert_eq!((roll.dice.as_str(), roll.rows.len()), ("1d2", 2));
        let sources = Sources {
            tables: Sources::tables_from([("B.md", bad.as_str()), ("A.md", good)]),
            items: Default::default(),
        };
        assert!(sources.roll("gems").unwrap_err().starts_with("B.md: "));
        assert!(sources.roll("coins").unwrap_err().contains("key “coins”."));
    }

    #[test]
    fn link_lines_show_their_names() {
        assert_eq!(
            shown("[[Items/Potion|Potion of Healing]]"),
            Some("Potion of Healing")
        );
        assert_eq!(shown("[[Potion]]"), Some("Potion"));
        for words in [
            "[[potion|Potion of Healing]]",
            "[[Potion]]",
            "A pearl",
            "[[Gem|Ruby | 50 gp]]",
            r"[[Gem\|Ruby | 50 gp]]",
            "[[Gem]] and [[Ring]]",
        ] {
            let line = Reward::new(words).line(4);
            let counted = Reward::parse(&line);
            assert_eq!(
                (counted.count, counted.line(1)),
                (4, words.to_owned()),
                "quantity and target survive"
            );
        }
        assert_eq!(
            shown("[Potion](splat:dnd2024:items/potion)"),
            Some("Potion")
        );
        assert_eq!(shown("30 gp"), None);
        assert_eq!(
            Reward::parse("[[2× Gold]]").line(3),
            "[[2× Gold|3× 2× Gold]]",
            "a count never consumes words from a link target"
        );
        assert_eq!(
            single_target("[[Items/Potion|Potion of Healing]]"),
            Some("Items/Potion")
        );
        assert_eq!(single_target("[Potion](splat:dnd2024:items/potion)"), None);
        assert_eq!(plain("Roll 2× gems"), "2 rolls on gems");
        assert_eq!(typed_times("Roll 2× ge"), 2);
        assert_eq!(typed_times("roll 3x"), 3);
        assert_eq!(typed_times("gems"), 1);
        assert_eq!(typed_times("Roll 99 gems"), MAX_ROLLS);
        assert!(too_many("Roll 99 gems") && !too_many("Roll 2 gems") && !too_many("gems"));
        assert_eq!(
            roll_input("Roll 2× xorn").unwrap().1,
            "xorn",
            "a count keeps the whole key"
        );
    }
}
