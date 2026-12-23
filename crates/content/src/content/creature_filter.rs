use super::Entry;
use serde_yaml_ng::Value;
use std::collections::{BTreeMap, BTreeSet};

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
const CONDITIONS: [&str; 14] = [
    "Blinded",
    "Charmed",
    "Deafened",
    "Exhaustion",
    "Frightened",
    "Grappled",
    "Incapacitated",
    "Invisible",
    "Paralyzed",
    "Petrified",
    "Poisoned",
    "Prone",
    "Restrained",
    "Stunned",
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    values: Vec<(Facet, String)>,
    tags: Vec<String>,
    challenge: Option<f64>,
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
            Filtered::Creature => Some(Self::of_creature(entry.fields.get("splat_creature"))),
            filtered => {
                let mut facets = Facets::default();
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

    pub fn challenge(&self) -> Option<f64> {
        self.challenge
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

    fn mentions(&self, word: &str) -> bool {
        self.texts().any(|v| v.to_lowercase().contains(word))
    }

    fn add(&mut self, facet: Facet, value: String) {
        if !value.is_empty() && !self.has_exact(facet, &value) {
            self.values.push((facet, value));
        }
    }

    fn has_exact(&self, facet: Facet, value: &str) -> bool {
        self.values.iter().any(|(f, v)| *f == facet && v == value)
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
                let known = DAMAGE_TYPES.into_iter().chain(CONDITIONS).find(|known| {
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
    times
        .map(
            |time| match time.starts_with(|c: char| c.is_ascii_digit()) {
                true => time.to_lowercase(),
                false => title_words(&time.to_lowercase()),
            },
        )
        .collect()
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
        (Facet::Attunement, Some(equipment)) => {
            let needs = equipment.get("attunement").and_then(Value::as_str);
            return needs.map(|needs| yes(needs != "none")).unwrap_or_default();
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

fn title_words(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_top(text: &str, separators: &[char]) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut depth = 0usize;
    let mut piece = String::new();
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 && separators.contains(&c) {
            pieces.push(piece.trim().to_owned());
            piece.clear();
        } else {
            piece.push(c);
        }
    }
    pieces.push(piece.trim().to_owned());
    pieces.retain(|p| !p.is_empty());
    pieces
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

pub type Choices = BTreeMap<Facet, Vec<(String, usize)>>;

pub fn choices<'a>(creatures: impl IntoIterator<Item = &'a Facets>) -> Choices {
    let mut counts = Counts::default();
    for facets in creatures {
        counts.add(facets, true);
    }
    counts.choices()
}

#[derive(Clone, Debug, Default)]
pub struct Counts(BTreeMap<Facet, BTreeMap<String, usize>>);

impl Counts {
    pub fn add(&mut self, facets: &Facets, add: bool) {
        for (facet, value) in &facets.values {
            let values = self.0.entry(*facet).or_default();
            if add {
                *values.entry(value.clone()).or_default() += 1;
            } else if let Some(count) = values.get_mut(value) {
                *count -= 1;
                if *count == 0 {
                    values.remove(value);
                }
            }
            if values.is_empty() {
                self.0.remove(facet);
            }
        }
    }

    pub fn choices(&self) -> Choices {
        self.0
            .iter()
            .map(|(&facet, values)| {
                let mut values: Vec<_> = values.iter().map(|(v, n)| (v.clone(), *n)).collect();
                values.sort_by_key(|(value, _)| facet.rank(value));
                (facet, values)
            })
            .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub words: String,
    terms: Vec<(Facet, String)>,
    challenge: (Option<f64>, Option<f64>),
}

impl Query {
    pub fn parse(text: &str) -> Query {
        let mut query = Query::default();
        let mut words = Vec::new();
        for token in quoted_tokens(&text.to_lowercase()) {
            if let Some((name, value)) = token.split_once(':')
                && let Some(facet) = Facet::named(name)
                && !value.is_empty()
            {
                if facet == Facet::Challenge
                    && let Some(range) = challenge_range(value)
                {
                    query.challenge = range;
                } else {
                    query.terms.push((facet, value.to_owned()));
                }
            } else {
                words.push(token);
            }
        }
        query.words = words.join(" ");
        query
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

    pub fn words_in(&self, name: &str, facets: &Facets) -> bool {
        let name = name.to_lowercase();
        self.words
            .split(' ')
            .filter(|w| !w.is_empty())
            .all(|word| name.contains(word) || facets.mentions(word))
    }
}

pub use crate::matching::Postings;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FACT_VALUES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Default)]
pub struct FactIndex {
    // None holds type tags, found in a search but absent from the menu.
    values: BTreeMap<Option<Facet>, BTreeMap<String, Vec<u32>>>,
    challenges: BTreeMap<i64, Vec<u32>>,
}

// f64::total_cmp order with both zeros under one key.
fn challenge_key(value: f64) -> i64 {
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

    pub fn apply(&mut self, id: u32, old: Option<&Facets>, new: Option<&Facets>) {
        for (facts, add) in [(old, false), (new, true)] {
            let Some(facts) = facts else { continue };
            let update = |list: &mut Vec<u32>| match (list.binary_search(&id), add) {
                (Err(i), true) => list.insert(i, id),
                (Ok(i), false) => {
                    list.remove(i);
                }
                _ => {}
            };
            for (key, text) in facts
                .values
                .iter()
                .map(|(f, s)| (Some(*f), s))
                .chain(facts.tags.iter().map(|s| (None, s)))
            {
                let group = self.values.entry(key).or_default();
                let value = text.to_ascii_lowercase();
                let ids = group.entry(value.clone()).or_default();
                update(ids);
                if ids.is_empty() {
                    group.remove(&value);
                }
            }
            if let Some(cr) = facts.challenge {
                let key = challenge_key(cr);
                let ids = self.challenges.entry(key).or_default();
                update(ids);
                if ids.is_empty() {
                    self.challenges.remove(&key);
                }
            }
        }
    }

    fn in_challenge(&self, (low, high): (Option<f64>, Option<f64>)) -> Option<Postings<'_>> {
        if low.is_none() && high.is_none() {
            return None;
        }
        let from = low.map_or(i64::MIN, challenge_key);
        let to = high.map_or(i64::MAX, challenge_key);
        if from > to {
            return Some(Postings::default());
        }
        Some(Postings::new(
            self.challenges
                .range(from..=to)
                .map(|(_, ids)| ids.as_slice())
                .collect(),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn postings(&self) -> Vec<(String, String, Vec<u32>)> {
        self.values
            .iter()
            .flat_map(|(key, values)| {
                values
                    .iter()
                    .map(move |(word, ids)| (format!("{key:?}"), word.clone(), ids.clone()))
            })
            .chain(
                self.challenges
                    .iter()
                    .map(|(cr, ids)| ("challenge".to_owned(), cr.to_string(), ids.clone())),
            )
            .collect()
    }

    pub fn filter_candidates(&self, filter: &Filter) -> Option<Postings<'_>> {
        filter
            .chosen
            .iter()
            .map(|(facet, chosen)| {
                let Some(group) = self.values.get(&Some(*facet)) else {
                    return Postings::default();
                };
                let lists = chosen
                    .iter()
                    .map(String::as_str)
                    .chain((*facet == Facet::Habitat).then_some(ANY_HABITAT))
                    .filter_map(|value| group.get(&value.to_ascii_lowercase()).map(Vec::as_slice))
                    .collect::<Vec<_>>();
                #[cfg(any(test, feature = "test-support"))]
                FACT_VALUES_READ.with(|read| read.set(read.get() + lists.len()));
                Postings::new(lists)
            })
            .chain(self.in_challenge(filter.challenge))
            .min_by_key(Postings::bound)
    }

    pub fn term_candidates(&self, query: &Query) -> Option<Postings<'_>> {
        query
            .terms
            .iter()
            .map(|(facet, term)| {
                let mut lists = Vec::new();
                for key in [Some(*facet), None] {
                    if let Some(group) = self.values.get(&key) {
                        for (word, ids) in group {
                            if word.to_lowercase().contains(term.as_str())
                                || (*facet == Facet::Habitat && word == "any")
                            {
                                lists.push(ids.as_slice());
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
            .min_by_key(Postings::bound)
    }
}

fn quoted_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
            }
            c => token.push(c),
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

fn challenge_range(text: &str) -> Option<(Option<f64>, Option<f64>)> {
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
            "| Size | Large |\n| Type | Aberration |\n| Alignment | Lawful Evil |\n| Speed | 10 ft., Swim 40 ft. |\n| Challenge | 10 (XP 5,900, or 7,200 in lair; PB +4) |\n| Senses | Darkvision 120 ft.; Passive Perception 20 |\n| Languages | Deep Speech; telepathy 120 ft. |\n| Habitat | Underdark, Underwater |",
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
    }

    #[test]
    fn any_habitat_is_found_under_every_habitat() {
        let facets = creature("| Habitat | Any |");
        let mut filter = Filter::default();
        filter.toggle(Facet::Habitat, "Arctic");
        assert!(filter.matches(&facets));
        assert!(Query::parse("habitat:desert").matches_facts(&facets));
    }

    #[test]
    fn search_terms_name_facts_and_plain_words_search_them() {
        let facets = aboleth();
        let query = Query::parse("Swim env:underdark cr:5-10");
        assert_eq!(query.words, "swim");
        assert!(query.names_facts());
        assert!(query.matches_facts(&facets));
        assert!(query.words_in("Aboleth", &facets));
        assert!(!Query::parse("cr:11+").matches_facts(&facets));
        assert!(!Query::parse("immune:fire").matches_facts(&facets));
        assert!(Query::parse("darkvision deep").words_in("Aboleth", &facets));
        assert!(!Query::parse("darkvision fire").words_in("Aboleth", &facets));
        assert!(Query::parse("language:\"deep speech\"").matches_facts(&facets));
        // An unknown fact name is a plain word.
        assert_eq!(Query::parse("note:x").words, "note:x");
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
