//! The loot list editor, for an encounter and for one creature's Changes. Each line is a row.
//! The add field takes the typed words with Enter, and offers the campaign's roll tables and
//! Library items while the DM types. A roll names its table from a list, so a key that no
//! table has shows on its row before play.
use crate::roll_table::Table;
use crate::state_context::{Slot, StateContext};
use splat::content::links::Inside;
use splat::content::loot::{Loot, MAX_ROLLS};
use std::sync::Arc;

pub use splat_campaign::loot::{Item, Sources};

use crate::matching::{LiteralIndex, NameList, Postings, Shown, name_rank};
use splat_content::content::creature_filter::{Choices, FactIndex, Filter, Query, choices};
use splat_content::dice::Random;
use std::collections::HashMap;

/// The most table suggestions under the quick field.
pub const MOST_TABLES: usize = 4;

pub const NO_SEPARATOR: &str =
    "Use one row for each item. A ; separates items in the roster table.";

/// Search the same usable items and marked tables as a run. The window shares one index
/// between all its open lists. Results are kept separately for each field.
pub struct Catalogue {
    generation: u64,
    pub sources: Arc<Sources>,
    pub choices: Choices,
    tables: NameList,
    by_key: HashMap<String, usize>,
    by_name: HashMap<String, Option<usize>>,
    by_link: HashMap<String, usize>,
    words: LiteralIndex,
    facts: FactIndex,
    all: Arc<Vec<usize>>,
}

pub fn catalogue(ctx: &StateContext) -> Option<Arc<Catalogue>> {
    const INDEX: Slot<Arc<Catalogue>> = Slot::new("loot_catalogue");
    let content = ctx.get(crate::requests::LINK_INDEX)?;
    let generation = content.generation();
    if let Some(index) = ctx.get(INDEX)
        && index.generation == generation
    {
        return Some(index);
    }
    let index = Arc::new(Catalogue::new(content.loot_sources(), generation));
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

impl Catalogue {
    fn new(sources: Arc<Sources>, generation: u64) -> Self {
        let items = &sources.items;
        let mut all: Vec<_> = (0..items.len()).collect();
        all.sort_by_key(|&i| &items[i].lower);
        let mut by_name = HashMap::new();
        let mut by_link = HashMap::new();
        // Full titles take precedence over titles with a price left off. A second match
        // makes a plain description ambiguous, even when a filter hides one item.
        let mut aliases = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            let name = folded(&item.name);
            if let Some(title) = without_price(&name) {
                aliases
                    .entry(title.to_owned())
                    .and_modify(|hit| *hit = None)
                    .or_insert(Some(i));
            }
            by_name
                .entry(name)
                .and_modify(|hit| *hit = None)
                .or_insert(Some(i));
            by_link.insert(item.link.clone(), i);
        }
        for (title, hit) in aliases {
            by_name.entry(title).or_insert(hit);
        }
        Self {
            generation,
            tables: NameList::new(sources.tables.iter().map(|t| t.key.as_str())),
            by_key: sources
                .tables
                .iter()
                .enumerate()
                .map(|(i, t)| (t.key.clone(), i))
                .collect(),
            by_name,
            by_link,
            words: LiteralIndex::new(items.len(), |i, add| {
                add(&items[i].lower.replace('’', "'"));
                for text in items[i].facts.texts() {
                    add(&text.to_lowercase());
                }
            }),
            facts: FactIndex::new(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| (i as u32, &item.facts)),
            ),
            choices: choices(items.iter().map(|item| &item.facts)),
            all: Arc::new(all),
            sources,
        }
    }

    /// A key lookup costs the same for every visible row of the editor.
    pub fn table(&self, key: &str) -> Option<&Table> {
        self.sources.tables.get(*self.by_key.get(key)?)
    }

    /// A count changes the visible words only. An explicit link always wins over
    /// a matching display name, even if the link no longer works.
    pub fn item(&self, line: &str) -> Option<&Item> {
        let uncounted;
        let line = if line.contains("× ") {
            uncounted = Reward::parse(line).line(1);
            &uncounted
        } else {
            line
        };
        let at = self.by_link.get(line).copied().or_else(|| {
            if shown(line).is_some() {
                return None;
            }
            *self.by_name.get(&folded(line))?
        })?;
        self.sources.items.get(at)
    }

    fn find_items(&self, typed: &str, filter: &Filter) -> Arc<Vec<usize>> {
        let query = Query::parse(&typed.replace('’', "'"));
        let Some(posting) = Postings::narrowest(
            [
                self.facts.filter_candidates(filter),
                self.facts.term_candidates(&query),
            ],
            |limit| self.words.containing(query.words.split(' '), limit),
        ) else {
            return self.all.clone();
        };
        let items = &self.sources.items;
        let mut matches: Vec<_> = posting
            .iter()
            .map(|&i| i as usize)
            .filter(|&i| {
                let item = &items[i];
                filter.matches(&item.facts)
                    && query.matches_facts(&item.facts)
                    && query.words_in(&item.lower.replace('’', "'"), &item.facts)
            })
            .collect();
        matches.sort_by_key(|&i| {
            (
                name_rank(&items[i].lower, &query.words).unwrap_or(4),
                &items[i].lower,
            )
        });
        Arc::new(matches)
    }
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Quick,
    Tables,
    Items,
}

/// Only the last search for this list. Dropping the list releases all its hits.
#[derive(Default)]
pub struct Search(std::cell::RefCell<Option<Matches>>);

#[derive(Clone)]
pub struct Matches {
    generation: u64,
    mode: Mode,
    typed: String,
    filter: Filter,
    pub tables: Option<Shown>,
    pub items: Arc<Vec<usize>>,
}

impl Search {
    pub fn find(&self, catalog: &Catalogue, mode: Mode, typed: &str, filter: &Filter) -> Matches {
        let mut last = self.0.borrow_mut();
        if let Some(found) = &*last
            && found.generation == catalog.generation
            && found.mode == mode
            && found.typed == typed
            && &found.filter == filter
        {
            return found.clone();
        }
        let roll = (mode == Mode::Quick).then(|| roll_input(typed)).flatten();
        let found = Matches {
            generation: catalog.generation,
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

/// Preview dice belong to this window and have no connection to a running fight.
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

/// Several links on one line are a description. Giving the first the whole
/// line as an alias would drop the words between it and the last.
pub fn single_target(line: &str) -> Option<&str> {
    Some(wiki(line)?.target)
}

/// Only a description or an alias can carry a count. A target such as
/// `[[2× Gold]]` is a note name, even when it looks like a counted reward.
pub struct Reward<'a> {
    pub count: u32,
    original: &'a str,
    link: Option<Inside<'a>>,
    words: &'a str,
}

impl<'a> Reward<'a> {
    /// A new description. Keep the DM's words, including any literal prefix.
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

    /// Write a count in the link's alias. Keep the target and the original separator.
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

/// The campaign's sources, from the index every page shares. The index keeps them, so they
/// are read once for each load of the campaign.
pub fn sources(ctx: &StateContext) -> Option<Arc<Sources>> {
    ctx.get(crate::requests::LINK_INDEX)
        .map(|index| index.loot_sources())
}

/// The table keys in one creature's loot that cannot roll, when the sources are known.
pub fn missing_in(ctx: &StateContext, loot: Option<&str>) -> Vec<String> {
    match (sources(ctx), loot) {
        (Some(sources), Some(loot)) => {
            let parts = splat::content::loot::parts(loot);
            sources.missing(parts.iter().map(String::as_str))
        }
        _ => Vec::new(),
    }
}

/// The words a link line shows: `[[Items/Potion|Potion of Healing]]` reads `Potion of Healing`.
pub fn shown(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(link) = wiki(line) {
        return Some(link.label.unwrap_or(link.target));
    }
    let inner = line.strip_prefix('[')?;
    let (name, rest) = inner.split_once("](")?;
    rest.ends_with(')').then_some(name)
}

fn wiki(line: &str) -> Option<Inside<'_>> {
    let inner = line.trim().strip_prefix("[[")?.strip_suffix("]]")?;
    (!inner.contains("]]")).then(|| Inside::of(inner))
}

/// The line in plain words, for a summary.
pub fn plain(line: &str) -> String {
    match Loot::parse(line) {
        Loot::Roll { times: 1, key } => format!("a roll on {key}"),
        Loot::Roll { times, key } => format!("{times} rolls on {key}"),
        Loot::Text(text) => shown(&text).unwrap_or(&text).to_owned(),
    }
}

pub const NO_TABLES: &str =
    "No roll tables yet. In a World note, select Add to roll tables under a table.";

/// After Roll, a count may end in × or have a separate × before the key.
/// Only a whole word is a separator. A key can start with x.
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

/// The count to keep when the DM picks a table, at most `MAX_ROLLS`.
pub fn typed_times(typed: &str) -> u32 {
    roll_input(typed).map_or(1, |(times, _)| times.clamp(1, MAX_ROLLS))
}

/// A roll with a count above what one line can hold.
pub fn too_many(typed: &str) -> bool {
    roll_input(typed).is_some_and(|(times, _)| times > MAX_ROLLS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Sources {
        Sources {
            tables: vec![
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
            ],
            items: vec![Item {
                name: "Potion of Healing".into(),
                lower: "potion of healing".into(),
                link: "[[Potion of Healing]]".into(),
                detail: "Potion".into(),
                source: "Book".into(),
                facts: splat_content::content::creature_filter::Facets::from_values([(
                    splat_content::content::creature_filter::Facet::Rarity,
                    "Common".into(),
                )]),
            }],
        }
    }

    #[test]
    fn typed_words_find_tables_and_items_and_roll_finds_tables_only() {
        use splat_content::content::creature_filter::Facet;
        let search = Search::default();
        let mut source = sources();
        let mut other = source.items[0].clone();
        other.link = "[[elsewhere|Potion of Healing]]".into();
        other.facts = Default::default();
        source.items.push(other);
        let catalog = Catalogue::new(Arc::new(source), 1);
        let mut filter = Filter::default();
        let hits = search.find(&catalog, Mode::Quick, "po", &filter);
        assert!(hits.tables.unwrap().is_empty());
        assert_eq!(hits.items.len(), 2);
        assert!(
            catalog.item("Potion of Healing").is_none(),
            "duplicate names must stay plain"
        );
        filter.toggle(Facet::Rarity, "Common");
        let filtered = search.find(&catalog, Mode::Items, "po", &filter);
        assert_eq!(&*filtered.items, &[0], "only a matching rarity qualifies");
        crate::matching::POSTINGS_READ.set(0);
        let again = search.find(&catalog, Mode::Items, "po", &filter);
        assert_eq!(again.items, filtered.items);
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
    fn each_picker_searches_only_its_own_sources() {
        let search = Search::default();
        let mut source = sources();
        let silk = &mut source.items[0];
        silk.name = "Roll of silk".into();
        silk.lower = silk.name.to_lowercase();
        silk.link = "[[Roll of silk]]".into();
        let catalog = Catalogue::new(Arc::new(source), 1);
        let filter = Filter::default();
        let hits = search.find(&catalog, Mode::Quick, "Roll of silk", &filter);
        assert!(
            hits.items.is_empty(),
            "Roll in the quick field asks for tables"
        );
        let items = search.find(&catalog, Mode::Items, "Roll of silk", &filter);
        let tables = search.find(&catalog, Mode::Tables, "silk", &filter);
        assert_eq!(
            (items.items.as_slice(), tables.items.len()),
            (&[0][..], 0),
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
        assert!(sources.problem("coins").unwrap().contains("No roll table"));
    }

    #[test]
    fn the_first_table_with_a_key_decides_it_and_a_bad_one_says_why() {
        let good = "<!-- splat:rolls key=gems dice=1d2 -->\n\n| d2 | Gem |\n|---|---|\n| 1 | Ruby |\n| 2 | Opal |\n";
        let bad = good.replace("| 2 | Opal |\n", "");
        let sources = Sources {
            tables: Sources::tables_from([("A.md", good), ("B.md", bad.as_str())]),
            items: Vec::new(),
        };
        let roll = sources.roll("gems").unwrap();
        assert_eq!((roll.dice.as_str(), roll.rows.len()), ("1d2", 2));
        let sources = Sources {
            tables: Sources::tables_from([("B.md", bad.as_str()), ("A.md", good)]),
            items: Vec::new(),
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
        assert_eq!(plain("[[Potion]]"), "Potion");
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
