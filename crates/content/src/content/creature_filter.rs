use super::{Entry, stat_blocks::title_words};
use imbl::{OrdMap, Vector};
use roaring::RoaringBitmap;
use serde_yaml_ng::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Filtered {
    Creature,
    Spell,
    Item,
    World,
}

impl Filtered {
    pub const ALL: [Filtered; 3] = [Filtered::Creature, Filtered::Spell, Filtered::Item];

    pub fn of_kind(kind: &str) -> Option<Filtered> {
        Filtered::ALL
            .into_iter()
            .find(|filtered| filtered.kind() == kind)
    }

    pub fn kind(self) -> &'static str {
        match self {
            Filtered::Creature => "creature",
            Filtered::Spell => "spell",
            Filtered::Item => "item",
            Filtered::World => "world",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            Filtered::Creature => "creatures",
            Filtered::Spell => "spells",
            Filtered::Item => "items",
            Filtered::World => "notes",
        }
    }
}

// Keep each filter's menu order, labels, search aliases and optional note fields together.
macro_rules! facets {
    ($( $kind:ident { $( $facet:ident => ($label:literal, $aliases:expr, $field:expr) ),+ $(,)? } )+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        pub enum Facet { $( $( $facet ),+ ),+ }

        impl Filtered {
            pub fn facets(self) -> &'static [Facet] {
                match self { $(Self::$kind => &[$(Facet::$facet),+]),+ }
            }
        }

        impl Facet {
            pub const ALL: [Facet; 24] = [$( $(Self::$facet),+ ),+];

            pub const fn filtered(self) -> Filtered {
                match self { $( $(Self::$facet)|+ => Filtered::$kind ),+ }
            }

            pub fn label(self) -> &'static str {
                match self { $( $(Self::$facet => $label),+ ),+ }
            }

            fn search_names(self) -> &'static [&'static str] {
                match self { $( $(Self::$facet => $aliases),+ ),+ }
            }

            fn field(self) -> Option<(&'static str, &'static str)> {
                match self { $( $(Self::$facet => $field),+ ),+ }
            }
        }
    };
}

facets! {
    Creature {
        Challenge => ("Challenge", &["cr", "challenge"], None),
        Type => ("Type", &["type"], None),
        Size => ("Size", &["size"], None),
        Habitat => ("Habitat", &["habitat", "environment", "env", "terrain"], None),
        Alignment => ("Alignment", &["alignment", "align"], None),
        Movement => ("Movement", &["speed", "movement", "move"], None),
        Senses => ("Senses", &["senses", "sense"], None),
        Languages => ("Languages", &["languages", "language", "lang"], None),
        Resistances => ("Resistances", &["resistances", "resistance", "resists", "resist"], None),
        Immunities => ("Immunities", &["immunities", "immunity", "immune"], None),
        Vulnerabilities => ("Vulnerabilities", &["vulnerabilities", "vulnerability", "vulnerable", "vuln"], None),
    }
    Spell {
        SpellLevel => ("Level", &["level", "lvl"], Some(("splat_spell", "level"))),
        School => ("School", &["school"], Some(("splat_spell", "school"))),
        SpellClass => ("Class", &["class", "classes"], Some(("splat_spell", "classes"))),
        CastingTime => ("Casting time", &["casting"], Some(("splat_spell", "casting_time"))),
        Concentration => ("Concentration", &["concentration"], Some(("splat_spell", "concentration"))),
        Ritual => ("Ritual", &["ritual"], Some(("splat_spell", "ritual"))),
    }
    Item {
        ItemKind => ("Kind", &[], Some(("splat_item", "rarity"))),
        ItemType => ("Type", &["category"], Some(("splat_item", "category"))),
        Rarity => ("Rarity", &["rarity"], Some(("splat_item", "rarity"))),
        Attunement => ("Attunement", &["attunement"], Some(("splat_item", "equipment"))),
    }
    World {
        WorldType => ("Type", &[], None),
        WorldStatus => ("Status", &[], None),
        WorldTag => ("Tag", &[], None),
    }
}

impl Facet {
    fn named(word: &str) -> Option<Facet> {
        Facet::ALL
            .into_iter()
            .find(|facet| facet.search_names().contains(&word))
    }

    /// Plain words of a search find these facts. The others need the fact's name: `ritual:yes`.
    fn in_words(self) -> bool {
        use Facet::*;
        !matches!(
            self,
            School | CastingTime | Concentration | Ritual | ItemKind | ItemType | Attunement
        )
    }

    /// Where a value stands among the others of its fact. Values of one rank go by their letters.
    pub fn rank(self, value: &str) -> usize {
        let among = |known: &[&str]| known.iter().position(|it| *it == value);
        match self {
            // An eighth is the smallest step.
            Facet::Challenge => challenge_value(value).map(|cr| (cr * 8.0) as usize),
            Facet::Size => among(&SIZES),
            // Cantrip first, then by number.
            Facet::SpellLevel if value == "Cantrip" => Some(0),
            Facet::SpellLevel => value.parse().ok(),
            Facet::CastingTime => among(&CASTING_TIMES).or_else(|| {
                let (amount, unit) = value.split_once(' ')?;
                let minutes = if unit.starts_with("hour") { 60 } else { 1 };
                Some(CASTING_TIMES.len() + amount.parse::<usize>().ok()? * minutes)
            }),
            Facet::ItemKind => among(&[MAGIC_ITEM, EQUIPMENT]),
            Facet::Rarity => among(&RARITIES),
            Facet::Concentration | Facet::Ritual | Facet::Attunement => among(&["Yes", "No"]),
            _ => Some(0),
        }
        .unwrap_or(usize::MAX)
    }
}

pub const MAGIC_ITEM: &str = "Magic item";
pub const EQUIPMENT: &str = "Equipment";
const CASTING_TIMES: [&str; 3] = ["Action", "Bonus Action", "Reaction"];

pub(super) const SIZES: [&str; 6] = ["Tiny", "Small", "Medium", "Large", "Huge", "Gargantuan"];
pub(super) const TYPES: [&str; 14] = [
    "Aberration",
    "Beast",
    "Celestial",
    "Construct",
    "Dragon",
    "Elemental",
    "Fey",
    "Fiend",
    "Giant",
    "Humanoid",
    "Monstrosity",
    "Ooze",
    "Plant",
    "Undead",
];

/// The type of a creature that this word names.
pub fn creature_type(word: &str) -> Option<&'static str> {
    let named = |known: &&str| known.eq_ignore_ascii_case(word.trim());
    TYPES.into_iter().find(named)
}

pub(super) const DAMAGE_TYPES: [&str; 13] = [
    "Acid",
    "Bludgeoning",
    "Cold",
    "Fire",
    "Force",
    "Lightning",
    "Necrotic",
    "Piercing",
    "Poison",
    "Psychic",
    "Radiant",
    "Slashing",
    "Thunder",
];

pub(super) const RARITIES: [&str; 8] = [
    "Common",
    "Uncommon",
    "Rare",
    "Very Rare",
    "Legendary",
    "Artifact",
    "Varies",
    "Same",
];
const SENSES: [&str; 4] = ["Blindsight", "Darkvision", "Tremorsense", "Truesight"];
const MOVEMENT: [&str; 4] = ["Burrow", "Climb", "Fly", "Swim"];

pub const ANY_HABITAT: &str = "Any";

/// The numbers that a search names with a word: `cr 3`, `lvl 2`, `ac 15`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    Challenge,
    Level,
    Armor,
}

pub type Range = (Option<f64>, Option<f64>);

impl Number {
    /// The words that name a number which stands after them: the number of an entry that the index
    /// has, if there is one, and the word that a text has for it.
    pub fn named(word: &str) -> Option<(Option<Self>, &str)> {
        match word {
            "cr" | "challenge" => Some((Some(Self::Challenge), word)),
            "level" | "lvl" => Some((Some(Self::Level), "level")),
            "ac" => Some((Some(Self::Armor), word)),
            "dc" | "hp" | "xp" => Some((None, word)),
            _ => None,
        }
    }

    /// `3`, `1/4`, `3-5`, `5+`.
    pub fn range(text: &str) -> Option<Range> {
        let known = |c: char| c.is_ascii_digit() || "/-+.".contains(c);
        let number = text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(known);
        number.then(|| challenge_range(text))?
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    values: Vec<(Facet, String)>,
    tags: Vec<String>,
    challenge: Option<f64>,
    armor: Option<f64>,
}

impl Facets {
    pub fn from_values(values: impl IntoIterator<Item = (Facet, String)>) -> Facets {
        let mut facets = Facets::default();
        for (facet, value) in values {
            facets.add(facet, value);
        }
        facets
    }

    pub fn of(entry: &Entry) -> Option<Facets> {
        match Filtered::of_kind(&entry.kind)? {
            Filtered::Creature => Some(Facets {
                armor: entry.stat("armor_class").map(|armor| armor as f64),
                ..Self::of_creature(entry.fields.get("splat_creature"))
            }),
            filtered => {
                let armor = entry.fields.get("splat_item").map(|item| &item["armor"]);
                let mut facets = Facets {
                    armor: armor.and_then(|armor| armor["base_ac"].as_f64()),
                    ..Facets::default()
                };
                for &facet in filtered.facets() {
                    let Some((group, key)) = facet.field() else {
                        continue;
                    };
                    let value = entry.fields.get(group).and_then(|group| group.get(key));
                    for word in field_words(facet, value) {
                        facets.add(facet, word);
                    }
                }
                Some(facets)
            }
        }
    }

    pub(super) fn of_creature(creature: Option<&Value>) -> Facets {
        let text = |key: &str| {
            creature
                .and_then(|c| c.get(key))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        };
        let mut facets = Facets::default();
        let size = text("size_options_text").or(text("size")).unwrap_or("");
        // `Large Swarm of Tiny Beasts` is a Large creature.
        let size = size.split(" Swarm").next().unwrap_or(size);
        facets.add_words(Facet::Size, size, &SIZES);
        let kind = text("type_options_text").or(text("type")).unwrap_or("");
        facets.add_words(Facet::Type, kind.split(" (").next().unwrap_or(kind), &TYPES);
        for tags in [text("tags_text"), kind.split_once(" (").map(|(_, t)| t)]
            .into_iter()
            .flatten()
        {
            for tag in split_top(tags.trim_matches(['(', ')']), &[',']) {
                if !tag.is_empty() && !tag.eq_ignore_ascii_case("your choice") {
                    facets.tags.push(title_words(&tag));
                }
            }
        }
        if let Some(alignment) = text("alignment") {
            facets.add(Facet::Alignment, title_words(alignment));
        }
        if let Some(cr) = text("cr_text").and_then(|t| t.split_whitespace().next())
            && let Some(value) = challenge_value(cr)
        {
            facets.challenge = Some(value);
            facets.add(Facet::Challenge, cr.to_owned());
        }
        if let Some(speed) = text("movement_text") {
            facets.add_words(Facet::Movement, speed, &MOVEMENT);
            if speed.to_lowercase().contains("hover") {
                facets.add(Facet::Movement, "Hover".into());
            }
        }
        if let Some(senses) = text("senses_text") {
            facets.add_words(Facet::Senses, senses, &SENSES);
        }
        if let Some(languages) = text("languages_text") {
            for language in languages_in(languages) {
                facets.add(Facet::Languages, language);
            }
        }
        for defence in creature_defences(creature) {
            facets.add(defence.facet, defence.kind.to_owned());
        }
        if let Some(habitat) = text("habitat_text") {
            for place in habitats_in(habitat) {
                facets.add(Facet::Habitat, place);
            }
        }
        facets
    }

    pub fn values(&self, facet: Facet) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .filter(move |(f, _)| *f == facet)
            .map(|(_, v)| v.as_str())
    }

    fn labels(&self) -> impl Iterator<Item = (Option<Facet>, String)> {
        let values = self.values.iter().map(|(f, s)| (Some(*f), s));
        values
            .chain(self.tags.iter().map(|s| (None, s)))
            .map(|(key, s)| (key, s.to_ascii_lowercase()))
    }

    fn numbers(&self) -> impl Iterator<Item = (Number, f64)> {
        let levels = self
            .values(Facet::SpellLevel)
            .filter_map(|level| match level {
                "Cantrip" => Some(0.),
                level => level.parse().ok(),
            });
        let levels = levels.map(|level| (Number::Level, level));
        let challenge = self.challenge.map(|cr| (Number::Challenge, cr));
        let armor = self.armor.map(|armor| (Number::Armor, armor));
        levels.chain(challenge).chain(armor)
    }

    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .filter(|(facet, _)| facet.in_words())
            .map(|(_, value)| value.as_str())
            .chain(self.tags.iter().map(String::as_str))
    }

    fn has(&self, facet: Facet, value: &str) -> bool {
        self.values(facet).any(|v| v.eq_ignore_ascii_case(value))
            || (facet == Facet::Habitat && self.values(facet).any(|v| v == ANY_HABITAT))
    }

    fn add(&mut self, facet: Facet, value: String) {
        let value = (facet, value);
        if !value.1.is_empty() && !self.values.contains(&value) {
            self.values.push(value);
        }
    }

    fn add_words(&mut self, facet: Facet, text: &str, known: &[&str]) {
        let words = text.split(|c: char| !c.is_alphanumeric());
        for word in known {
            if words.clone().any(|w| w.eq_ignore_ascii_case(word)) {
                self.add(facet, (*word).to_owned());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defence {
    pub facet: Facet,
    pub kind: &'static str,
    pub limit: Option<String>,
}

impl Defence {
    pub fn damage(&self) -> bool {
        DAMAGE_TYPES.contains(&self.kind)
    }
}

pub fn defences(entry: &Entry) -> Vec<Defence> {
    creature_defences(entry.fields.get("splat_creature"))
}

fn creature_defences(creature: Option<&Value>) -> Vec<Defence> {
    let mut found = Vec::new();
    for (facet, key) in [
        (Facet::Resistances, "resistances_text"),
        (Facet::Immunities, "immunities_text"),
        (Facet::Vulnerabilities, "vulnerabilities_text"),
    ] {
        let Some(text) = creature
            .and_then(|c| c.get(key))
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            continue;
        };
        for group in split_top(text, &[';']) {
            let pieces: Vec<(String, String)> = split_top(&group, &[','])
                .iter()
                .map(|piece| {
                    let piece = piece.trim_start_matches("and ").trim();
                    let (word, rest) = piece.split_once(char::is_whitespace).unwrap_or((piece, ""));
                    let rest = rest.trim().to_lowercase();
                    let rest = match rest.strip_prefix("damage") {
                        Some(after) if after.is_empty() || after.starts_with(' ') => {
                            after.trim().to_owned()
                        }
                        _ => rest,
                    };
                    (word.to_lowercase(), rest)
                })
                .collect();
            let shared = pieces
                .last()
                .map(|(_, rest)| rest.clone())
                .unwrap_or_default();
            for (word, rest) in &pieces {
                let conditions = crate::combat::CONDITIONS.map(|(_, name)| name);
                let known = DAMAGE_TYPES.into_iter().chain(conditions).find(|known| {
                    word.split(|c: char| !c.is_alphanumeric())
                        .any(|part| part == known.to_lowercase())
                });
                let limit = if rest.is_empty() { &shared } else { rest };
                if let Some(kind) = known {
                    found.push(Defence {
                        facet,
                        kind,
                        limit: (!limit.is_empty()).then(|| limit.clone()),
                    });
                }
            }
        }
    }
    found
}

/// `Action or Ritual` is an action, and `Reaction, which you take when …` a reaction.
fn casting_times(value: &Value) -> Vec<String> {
    let unit = value.get("unit").unwrap_or(value).as_str().unwrap_or("");
    let amount = value.get("amount").and_then(Value::as_u64);
    let text = amount.map_or(unit.to_owned(), |amount| format!("{amount} {unit}"));
    let times = text.split(',').next().unwrap_or("").split(" or ");
    let times = times.map(|time| time.split(" (").next().unwrap_or("").trim());
    let times = times.filter(|time| !time.is_empty() && !time.eq_ignore_ascii_case("ritual"));
    let word = |time: &str| match time.starts_with(|c: char| c.is_ascii_digit()) {
        true => time.to_lowercase(),
        false => title_words(&time.to_lowercase()),
    };
    times.map(word).collect()
}

fn field_words(facet: Facet, value: Option<&Value>) -> Vec<String> {
    let yes = |on: bool| vec![if on { "Yes" } else { "No" }.to_owned()];
    match (facet, value) {
        (Facet::ItemKind, Some(_)) => return vec![MAGIC_ITEM.to_owned()],
        (Facet::ItemKind, None) => return vec![EQUIPMENT.to_owned()],
        (Facet::CastingTime, Some(time)) => return casting_times(time),
        (Facet::Concentration | Facet::Ritual, Some(on)) => {
            return on.as_bool().map(yes).unwrap_or_default();
        }
        (Facet::Attunement, equipment) => {
            let needs = equipment.and_then(|equipment| equipment.get("attunement")?.as_str());
            return yes(needs.is_some_and(|needs| needs != "none"));
        }
        _ => {}
    }
    let word = |value: &Value| match value {
        Value::Number(n) if facet == Facet::SpellLevel => Some(match n.as_u64() {
            Some(0) => "Cantrip".to_owned(),
            _ => n.to_string(),
        }),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.trim().is_empty() => {
            let words = title_words(&s.trim().replace('_', " ").to_lowercase());
            // `rarity_varies` and `varies` are one rarity.
            Some(match words.as_str() {
                "Rarity Varies" => "Varies".to_owned(),
                _ => words,
            })
        }
        _ => None,
    };
    match value {
        Some(Value::Sequence(values)) => values.iter().filter_map(word).collect(),
        Some(value) => word(value).into_iter().collect(),
        None => Vec::new(),
    }
}

pub fn challenge_value(text: &str) -> Option<f64> {
    match text.split_once('/') {
        Some((top, bottom)) => {
            let bottom: f64 = bottom.parse().ok()?;
            (bottom > 0.0).then_some(top.parse::<f64>().ok()? / bottom)
        }
        None => text.parse().ok(),
    }
}

fn split_top(text: &str, separators: &[char]) -> Vec<String> {
    let pieces = super::spell_list::list_items(text, separators).into_iter();
    let pieces = pieces.map(str::trim).filter(|piece| !piece.is_empty());
    pieces.map(str::to_owned).collect()
}

fn habitats_in(text: &str) -> Vec<String> {
    let mut places = Vec::new();
    for piece in split_top(text, &[',', ';']) {
        match piece.split_once(" (") {
            Some((head, planes)) => {
                for plane in split_top(planes.trim_end_matches(')'), &[',']) {
                    places.push(format!("{} ({plane})", title_words(head)));
                }
            }
            None => places.push(title_words(&piece)),
        }
    }
    places
}

fn languages_in(text: &str) -> Vec<String> {
    let mut languages = Vec::new();
    for piece in split_top(text, &[',', ';']) {
        let lower = piece.to_lowercase();
        if lower.contains("telepathy") {
            languages.push("Telepathy".to_owned());
            continue;
        }
        let mut piece = piece.as_str();
        for prefix in ["and ", "Understands ", "understands "] {
            piece = piece.strip_prefix(prefix).unwrap_or(piece);
        }
        let piece = piece
            .split(" but ")
            .next()
            .unwrap_or(piece)
            .split(" plus ")
            .next()
            .unwrap_or(piece);
        for name in piece.split(" and ") {
            let name = name.split(" (").next().unwrap_or(name).trim();
            let words = name.split_whitespace().count();
            if name.chars().next().is_some_and(char::is_uppercase)
                && words <= 2
                && name != "None"
                && !languages.iter().any(|l| l == name)
            {
                languages.push(name.to_owned());
            }
        }
    }
    languages
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Filter {
    pub chosen: BTreeMap<Facet, BTreeSet<String>>,
    pub challenge: (Option<f64>, Option<f64>),
}

impl Filter {
    pub fn kinds(&self) -> Vec<Filtered> {
        Filtered::ALL
            .into_iter()
            .filter(|kind| {
                (*kind == Filtered::Creature && self.challenge != (None, None))
                    || self
                        .chosen
                        .iter()
                        .any(|(facet, values)| !values.is_empty() && facet.filtered() == *kind)
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    pub fn count(&self) -> usize {
        self.chosen.values().map(BTreeSet::len).sum::<usize>()
            + usize::from(self.challenge != (None, None))
    }

    pub fn toggle(&mut self, facet: Facet, value: &str) {
        let values = self.chosen.entry(facet).or_default();
        if !values.remove(value) {
            values.insert(value.to_owned());
        }
        if values.is_empty() {
            self.chosen.remove(&facet);
        }
    }

    pub fn part(&self, facets: &[Facet]) -> Filter {
        let mut part = Self::default();
        part.set_part(facets, self.clone());
        part
    }

    pub fn set_part(&mut self, facets: &[Facet], part: Filter) {
        self.chosen.retain(|facet, _| !facets.contains(facet));
        self.chosen.extend(
            part.chosen
                .into_iter()
                .filter(|(facet, values)| facets.contains(facet) && !values.is_empty()),
        );
        if facets.contains(&Facet::Challenge) {
            self.challenge = part.challenge;
        }
    }

    pub fn is_chosen(&self, facet: Facet, value: &str) -> bool {
        self.chosen.get(&facet).is_some_and(|v| v.contains(value))
    }

    pub fn matches(&self, facets: &Facets) -> bool {
        self.chosen
            .iter()
            .all(|(facet, values)| values.iter().any(|v| facets.has(*facet, v)))
            && in_range(facets.challenge, self.challenge)
    }

    pub fn widened_to(&self, facets: &Facets) -> Filter {
        let mut wider = self.clone();
        for (facet, values) in &mut wider.chosen {
            if !values.iter().any(|value| facets.has(*facet, value)) {
                let own: Vec<String> = facets.values(*facet).map(str::to_owned).collect();
                if own.is_empty() {
                    values.clear();
                } else {
                    values.extend(own);
                }
            }
        }
        wider.chosen.retain(|_, values| !values.is_empty());
        if !in_range(facets.challenge, wider.challenge) {
            wider.challenge = (None, None);
        }
        wider
    }
}

fn in_range(value: Option<f64>, (low, high): (Option<f64>, Option<f64>)) -> bool {
    if low.is_none() && high.is_none() {
        return true;
    }
    value.is_some_and(|v| low.is_none_or(|l| v >= l) && high.is_none_or(|h| v <= h))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FACT_NOTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static FACT_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn visited() {
    #[cfg(any(test, feature = "test-support"))]
    FACT_VISITS.set(FACT_VISITS.get() + 1);
}

/// The counts in menu order. A snapshot shares the unchanged rows of each long menu.
pub type Choices = BTreeMap<Facet, Vector<(String, usize)>>;

pub fn choices<'a>(creatures: impl IntoIterator<Item = &'a Facets>) -> Choices {
    let mut counts = BTreeMap::<Facet, BTreeMap<String, usize>>::new();
    for facts in creatures {
        for (facet, value) in &facts.values {
            visited();
            let values = counts.entry(*facet).or_default();
            *values.entry(value.clone()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .map(|(facet, counts)| {
            let mut values: Vec<_> = counts.into_iter().collect();
            values.sort_by_key(|(value, _)| facet.rank(value));
            (facet, values.into())
        })
        .collect()
}

pub fn change_choices(choices: &mut Choices, old: Option<&Facets>, new: Option<&Facets>) {
    let [old, new] = [old, new].map(|facts| {
        facts
            .into_iter()
            .flat_map(|facts| &facts.values)
            .collect::<BTreeSet<_>>()
    });
    for &key in old.symmetric_difference(&new) {
        let (facet, value) = key;
        let add = new.contains(key);
        let values = choices.entry(*facet).or_default();
        let rank = facet.rank(value);
        let place = values.binary_search_by(|(word, _)| {
            visited();
            facet.rank(word).cmp(&rank).then_with(|| word.cmp(value))
        });
        match (place, add) {
            (Err(at), true) => values.insert(at, (value.clone(), 1)),
            (Ok(at), true) => values[at].1 += 1,
            (Ok(at), false) if values[at].1 > 1 => values[at].1 -= 1,
            (Ok(at), false) => {
                values.remove(at);
                if values.is_empty() {
                    choices.remove(facet);
                }
            }
            (Err(_), false) => {}
        }
    }
}

/// The facts that a search asks for by name: `cr:3`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    terms: Vec<(Facet, String)>,
    challenge: Range,
}

impl Query {
    /// False when the word names no fact.
    pub fn take(&mut self, word: &str) -> bool {
        let named = word.split_once(':').filter(|(_, value)| !value.is_empty());
        let named = named.and_then(|(name, value)| Some((Facet::named(name)?, value)));
        let Some((facet, value)) = named else {
            return false;
        };
        match challenge_range(value).filter(|_| facet == Facet::Challenge) {
            Some(range) => self.challenge = range,
            None => self.terms.push((facet, value.to_owned())),
        }
        true
    }

    pub fn names_facts(&self) -> bool {
        !self.terms.is_empty() || self.challenge != (None, None)
    }

    pub fn accepts_facts(&self, facets: Option<&Facets>) -> bool {
        !self.names_facts() || facets.is_some_and(|facets| self.matches_facts(facets))
    }

    pub fn matches_facts(&self, facets: &Facets) -> bool {
        self.terms.iter().all(|(facet, term)| {
            facets
                .values(*facet)
                .any(|v| v.to_lowercase().contains(term.as_str()))
                || (*facet == Facet::Habitat && facets.values(*facet).any(|v| v == ANY_HABITAT))
                || (*facet == Facet::Type
                    && facets
                        .tags
                        .iter()
                        .any(|t| t.to_lowercase().contains(term.as_str())))
        }) && in_range(facets.challenge, self.challenge)
    }
}

pub use crate::matching::Postings;

/// A common fact can have every note. Keep it in shared chunks and lend a flat slice
/// only when a search chooses this list.
#[derive(Clone, Default)]
pub(crate) struct FactList {
    ids: Vector<u32>,
    flat: OnceLock<Arc<[u32]>>,
    mask: OnceLock<Arc<RoaringBitmap>>,
}

impl FactList {
    pub(crate) fn ids(&self) -> &Vector<u32> {
        &self.ids
    }

    pub(crate) fn read(&self) -> &[u32] {
        let first = self.ids.leaves().next().unwrap_or_default();
        if first.len() == self.ids.len() {
            return first;
        }
        self.flat.get_or_init(|| self.ids.iter().copied().collect())
    }

    pub(crate) fn mask(&self) -> &RoaringBitmap {
        self.mask.get_or_init(|| {
            let ids = self.ids.iter().copied().inspect(|_| visited());
            Arc::new(ids.collect())
        })
    }

    fn change(&mut self, id: u32, add: bool) {
        self.flat.take();
        self.mask.take();
        if add && self.ids.back().is_none_or(|&last| id > last) {
            self.ids.push_back(id);
            return;
        }
        let place = self.ids.binary_search_by(|value| {
            visited();
            value.cmp(&id)
        });
        match (place, add) {
            (Err(at), true) => self.ids.insert(at, id),
            (Ok(at), false) => {
                self.ids.remove(at);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Default)]
pub struct FactIndex {
    // None holds type tags, found in a search but absent from the menu.
    values: OrdMap<Option<Facet>, OrdMap<String, FactList>>,
    numbers: OrdMap<(Number, i64), FactList>,
}

// f64::total_cmp order with both zeros under one key.
fn number_key(value: f64) -> i64 {
    let bits = (value + 0.0).to_bits() as i64;
    if bits < 0 { bits ^ i64::MAX } else { bits }
}

impl FactIndex {
    pub fn new<'a>(creatures: impl IntoIterator<Item = (u32, &'a Facets)>) -> Self {
        let mut index = Self::default();
        for (id, facts) in creatures {
            index.apply(id, None, Some(facts));
        }
        index
    }

    /// A catalogue that ranks matches in groups needs each fact as a set.
    /// Build those sets with the catalogue, before the first search.
    pub fn for_search<'a>(rows: impl IntoIterator<Item = (u32, &'a Facets)>) -> Self {
        let index = Self::new(rows);
        let values = index.values.values().flat_map(|group| group.values());
        for list in values.chain(index.numbers.values()) {
            list.mask();
        }
        index
    }

    pub fn apply(&mut self, id: u32, old: Option<&Facets>, new: Option<&Facets>) {
        #[cfg(any(test, feature = "test-support"))]
        FACT_NOTES.set(FACT_NOTES.get() + 1);
        if old == new {
            return;
        }
        let [before, after] = [old, new].map(|facts| {
            facts
                .into_iter()
                .flat_map(Facets::labels)
                .collect::<BTreeSet<_>>()
        });
        for key @ (facet, value) in before.symmetric_difference(&after) {
            let group = self.values.entry(*facet).or_default();
            let list = group.entry(value.clone()).or_default();
            list.change(id, after.contains(key));
            if list.ids.is_empty() {
                group.remove(value);
            }
        }
        let [before, after] = [old, new].map(|facts| {
            facts
                .into_iter()
                .flat_map(Facets::numbers)
                .map(|(number, value)| (number, number_key(value)))
                .collect::<BTreeSet<_>>()
        });
        for key in before.symmetric_difference(&after) {
            let list = self.numbers.entry(*key).or_default();
            list.change(id, after.contains(key));
            if list.ids.is_empty() {
                self.numbers.remove(key);
            }
        }
    }

    fn in_challenge(&self, range: Range) -> Option<Postings<'_>> {
        (range != (None, None)).then(|| self.in_range(Number::Challenge, range))
    }

    /// The entries whose number is in the range.
    pub fn in_range(&self, number: Number, (low, high): Range) -> Postings<'_> {
        let from = low.map_or(i64::MIN, number_key);
        let to = high.map_or(i64::MAX, number_key);
        if from > to {
            return Postings::default();
        }
        let values = self.numbers.range((number, from)..=(number, to));
        Postings::new(values.map(|(_, ids)| ids).collect())
    }

    /// A menu accepts any selected value of one fact. Each fact, named
    /// term and range must hold. With no restrictions every row qualifies.
    pub fn matching(&self, filter: &Filter, query: &Query) -> Option<RoaringBitmap> {
        self.filters(filter)
            .chain(self.terms(query))
            .map(|group| group.mask())
            .reduce(|left, right| left & right)
    }

    pub fn filter_candidates(&self, filter: &Filter) -> Option<Postings<'_>> {
        self.filters(filter).min_by_key(Postings::bound)
    }

    fn filters<'a>(&'a self, filter: &Filter) -> impl Iterator<Item = Postings<'a>> {
        filter
            .chosen
            .iter()
            .map(move |(facet, chosen)| {
                let Some(group) = self.values.get(&Some(*facet)) else {
                    return Postings::default();
                };
                let lists = chosen
                    .iter()
                    .map(String::as_str)
                    .chain((*facet == Facet::Habitat).then_some(ANY_HABITAT))
                    .filter_map(|value| group.get(&value.to_ascii_lowercase()))
                    .collect::<Vec<_>>();
                Postings::new(lists)
            })
            .chain(self.in_challenge(filter.challenge))
    }

    pub fn term_candidates(&self, query: &Query) -> Option<Postings<'_>> {
        self.terms(query).min_by_key(Postings::bound)
    }

    fn terms<'a>(&'a self, query: &Query) -> impl Iterator<Item = Postings<'a>> {
        query
            .terms
            .iter()
            .map(move |(facet, term)| {
                let mut lists = Vec::new();
                for key in [Some(*facet), None] {
                    if let Some(group) = self.values.get(&key) {
                        for (word, ids) in group {
                            if word.to_lowercase().contains(term.as_str())
                                || (*facet == Facet::Habitat && word == "any")
                            {
                                lists.push(ids);
                            }
                        }
                    }
                    if *facet != Facet::Type {
                        break;
                    }
                }
                Postings::new(lists)
            })
            .chain(self.in_challenge(query.challenge))
    }
}

/// The words of a search, and whether each starts with a quotation mark. An open quote goes on to
/// the end.
pub(crate) fn quoted_tokens(text: &str) -> Vec<(String, bool)> {
    let mut tokens = Vec::new();
    let mut token = (String::new(), false);
    let mut quoted = false;
    for c in text.chars().chain([' ']) {
        match c {
            '"' => {
                quoted = !quoted;
                token.1 |= quoted && token.0.is_empty();
            }
            c if c.is_whitespace() && !quoted => {
                let whole = std::mem::take(&mut token);
                tokens.extend(Some(whole).filter(|(words, _)| !words.is_empty()));
            }
            c => token.0.push(c),
        }
    }
    if quoted {
        token.0.truncate(token.0.trim_end().len());
        tokens.extend(Some(token).filter(|(words, _)| !words.is_empty()));
    }
    tokens
}

fn challenge_range(text: &str) -> Option<Range> {
    if let Some(low) = text.strip_suffix('+') {
        return Some((Some(challenge_value(low)?), None));
    }
    if let Some(high) = text.strip_prefix('-') {
        return Some((None, Some(challenge_value(high)?)));
    }
    if let Some((low, high)) = text.split_once('-') {
        return Some((Some(challenge_value(low)?), Some(challenge_value(high)?)));
    }
    let value = challenge_value(text)?;
    Some((Some(value), Some(value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::asked::Asked;

    fn entry(fields: &str) -> Entry {
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: 8dc91c9b-4e6d-51e8-97a0-6f23bafeb1ef\nsplat_kind: creature\nsplat_name: Test\n---\n\n# Test\n\n## Stat block\n\n| Stat | Value |\n| --- | --- |\n{fields}\n"
        );
        Entry::parse("creatures/test.md", &text).expect("creature parses")
    }

    fn creature(fields: &str) -> Facets {
        Facets::of(&entry(fields)).expect("creature facets")
    }

    fn aboleth() -> Facets {
        creature(
            "| Size | Large |\n| Type | Aberration |\n| Alignment | Lawful Evil |\n| Speed | 10 ft., Swim 40 ft. |\n| Challenge | 10 (XP 5,900, or 7,200 in lair; PB +4) |\n| Senses | Darkvision 120 ft.; Passive Perception 20 |\n| Immunities | Poison; Unconscious |\n| Languages | Deep Speech; telepathy 120 ft. |\n| Habitat | Underdark, Underwater |",
        )
    }

    #[test]
    fn stat_block_rows_become_facts() {
        let facets = aboleth();
        let values = |facet| facets.values(facet).collect::<Vec<_>>();
        assert_eq!(values(Facet::Size), ["Large"]);
        assert_eq!(values(Facet::Type), ["Aberration"]);
        assert_eq!(values(Facet::Alignment), ["Lawful Evil"]);
        assert_eq!(values(Facet::Challenge), ["10"]);
        assert_eq!(values(Facet::Movement), ["Swim"]);
        assert_eq!(values(Facet::Senses), ["Darkvision"]);
        assert_eq!(values(Facet::Immunities), ["Poison", "Unconscious"]);
        assert_eq!(values(Facet::Languages), ["Deep Speech", "Telepathy"]);
        assert_eq!(values(Facet::Habitat), ["Underdark", "Underwater"]);
    }

    #[test]
    fn a_limit_at_the_end_of_a_list_holds_for_each_type_in_it() {
        let entry = entry(
            "| Resistances | Cold; Bludgeoning, Piercing, and Slashing from nonmagical attacks |",
        );
        let limits: Vec<_> = defences(&entry)
            .into_iter()
            .map(|defence| (defence.kind, defence.limit))
            .collect();
        let limit = || Some("from nonmagical attacks".to_owned());
        assert_eq!(limits[0], ("Cold", None));
        assert_eq!(limits[1], ("Bludgeoning", limit()));
        assert_eq!(limits[3], ("Slashing", limit()));
    }

    #[test]
    fn a_filter_needs_one_chosen_value_of_each_fact() {
        let facets = aboleth();
        let mut filter = Filter::default();
        filter.toggle(Facet::Habitat, "Forest");
        assert!(!filter.matches(&facets));
        filter.toggle(Facet::Habitat, "Underwater");
        assert!(filter.matches(&facets));
        filter.toggle(Facet::Size, "Huge");
        assert!(!filter.matches(&facets));
        filter.toggle(Facet::Size, "Huge");
        filter.challenge = (Some(11.0), None);
        assert!(!filter.matches(&facets));
        filter.challenge = (Some(5.0), Some(10.0));
        assert!(filter.matches(&facets));
        assert_eq!(filter.count(), 3);

        use crate::matching::POSTINGS_READ;
        use roaring::RoaringBitmap;
        let examples = [
            facets,
            creature("| Habitat | Any |\n| Type | Humanoid (elf) |\n| Challenge | 6 |"),
            creature("| Habitat | Forest |\n| Type | Beast |\n| Challenge | 11 |"),
            Facets::from_values([(Facet::Rarity, "Uncommon".into())]),
        ];
        let mut rarity = Filter::default();
        rarity.toggle(Facet::Rarity, "uncommon");
        let all = Filter::default();
        let mut work = Vec::new();
        for count in [128u32, 10_000] {
            let row = |at: u32| &examples[at as usize % examples.len()];
            let before = FactIndex::for_search((0..count).map(|at| (at, row(at))));
            for (menu, words, quarters) in [
                (&all, "", 4),
                (&filter, "", 2),
                (&filter, "type:elf env:desert", 1),
                (&filter, "cr:7+ env:water", 1),
                (&all, "cr:6-10 type:beast", 0),
                (&rarity, "rarity:comm", 1),
                (&all, "habitat:desert", 1),
                (&all, "size:huge", 0),
            ] {
                let query = Asked::read(words).facts;
                let passes = |&at: &u32| menu.matches(row(at)) && query.matches_facts(row(at));
                let expected: RoaringBitmap = (0..count).filter(passes).collect();
                assert_eq!(expected.len(), u64::from(count / 4) * quarters, "{words}");
                POSTINGS_READ.set(0);
                FACT_VISITS.set(0);
                let matches = before.matching(menu, &query);
                let found = matches.unwrap_or_else(|| (0..count).collect());
                assert_eq!(found, expected, "{words} in {count} entries");
                work.push((POSTINGS_READ.get(), FACT_VISITS.get()));
            }

            let mut changed = before.clone();
            changed.apply(0, Some(row(0)), Some(row(2)));
            let query = Asked::read("env:underdark").facts;
            let keeps = |index: &FactIndex| index.matching(&all, &query).unwrap().contains(0);
            assert!(keeps(&before));
            assert!(!keeps(&changed));
        }
        assert!(
            work.iter().all(|&cost| cost == (0, 0)),
            "positions and facts read for 128 and 10,000 entries: {work:?}"
        );
    }

    #[test]
    fn any_habitat_is_found_under_every_habitat() {
        let facets = creature("| Habitat | Any |");
        let mut filter = Filter::default();
        filter.toggle(Facet::Habitat, "Arctic");
        assert!(filter.matches(&facets));
        assert!(Asked::read("habitat:desert").facts.matches_facts(&facets));
    }

    #[test]
    fn a_search_asks_for_facts_by_name() {
        let facets = aboleth();
        let asked = Asked::read("Swim env:underdark cr:5-10");
        assert_eq!(asked.phrases, ["swim"]);
        assert!(asked.facts.names_facts());
        for (words, found) in [
            ("env:underdark cr:5-10", true),
            ("habitat:desert", false),
            ("cr:11+", false),
            ("immune:fire", false),
            ("immune:unconscious", true),
            ("language:\"deep speech\"", true),
        ] {
            assert_eq!(
                Asked::read(words).facts.matches_facts(&facets),
                found,
                "{words}"
            );
        }
        // An unknown fact name is a plain word.
        assert_eq!(Asked::read("note:x").phrases, ["note:x"]);
    }

    #[test]
    fn a_casting_time_is_the_action_that_it_takes() {
        for (time, expected) in [
            ("Action or Ritual", &["Action"][..]),
            ("Bonus action", &["Bonus Action"]),
            ("Reaction, which you take when you fall", &["Reaction"]),
            ("1 minute or Ritual", &["1 minute"]),
            ("{amount: 8, unit: hours}", &["8 hours"]),
        ] {
            let time: Value = serde_yaml_ng::from_str(time).unwrap();
            assert_eq!(casting_times(&time), expected);
        }
        let mut times = ["1 hour", "Reaction", "10 minutes", "Action"];
        times.sort_by_key(|time| Facet::CastingTime.rank(time));
        assert_eq!(times, ["Action", "Reaction", "10 minutes", "1 hour"]);
    }
}
