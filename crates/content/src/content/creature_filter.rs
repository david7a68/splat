//! Entry facts for finding entries. A creature has habitat, type, size, alignment, challenge,
//! movement, senses, languages and damage or condition defences, from its Stat block fields. A
//! spell has its level and classes, and an item its rarity, each read from one field
//! ([`Facet::field`]). A filter keeps the entries that have one of the chosen values for each
//! fact, and search words can name these facts too.
use super::Entry;
use serde_yaml_ng::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Facet {
    Habitat,
    Type,
    Size,
    Alignment,
    Challenge,
    Movement,
    Senses,
    Languages,
    Resistances,
    Immunities,
    Vulnerabilities,
    SpellLevel,
    SpellClass,
    Rarity,
    /// A World note's type, status and tag (`world::facets` reads them).
    WorldType,
    WorldStatus,
    WorldTag,
}

/// The kinds of entry that have facts, each with its own facts in the filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Filtered {
    Creature,
    Spell,
    Item,
    /// The World list's notes. Their facts come from the World note reader (`world::facets`),
    /// not from [`Facets::of`], so World is not in [`Filtered::ALL`].
    World,
}

impl Filtered {
    pub const ALL: [Filtered; 3] = [Filtered::Creature, Filtered::Spell, Filtered::Item];

    /// The kind of an entry's `splat_kind`, or None for a kind without facts.
    pub fn of_kind(kind: &str) -> Option<Filtered> {
        Filtered::ALL
            .into_iter()
            .find(|filtered| filtered.kind() == kind)
    }

    /// The entry kind, as `splat_kind` names it.
    pub fn kind(self) -> &'static str {
        match self {
            Filtered::Creature => "creature",
            Filtered::Spell => "spell",
            Filtered::Item => "item",
            Filtered::World => "world",
        }
    }

    /// The kind's facts, in the menu's order: the part of [`Facet::ALL`] whose
    /// [`Facet::filtered`] is this kind.
    pub fn facets(self) -> &'static [Facet] {
        let all = &Facet::ALL[..];
        let from = all.iter().position(|facet| facet.filtered() == self);
        let to = all.iter().rposition(|facet| facet.filtered() == self);
        match (from, to) {
            (Some(from), Some(to)) => &all[from..=to],
            _ => &[],
        }
    }

    /// The kind's entries in a sentence: `No spells match these filters.`
    pub fn plural(self) -> &'static str {
        match self {
            Filtered::Creature => "creatures",
            Filtered::Spell => "spells",
            Filtered::Item => "items",
            Filtered::World => "notes",
        }
    }
}

impl Facet {
    /// Each kind's facts are next to each other, and each kind in [`Filtered::ALL`] has one,
    /// or the build fails ([`Facet::grouped`]): [`Filtered::facets`] cuts its kind's part out.
    pub const ALL: [Facet; 17] = [
        Facet::Habitat,
        Facet::Type,
        Facet::Size,
        Facet::Alignment,
        Facet::Challenge,
        Facet::Movement,
        Facet::Senses,
        Facet::Languages,
        Facet::Resistances,
        Facet::Immunities,
        Facet::Vulnerabilities,
        Facet::SpellLevel,
        Facet::SpellClass,
        Facet::Rarity,
        Facet::WorldType,
        Facet::WorldStatus,
        Facet::WorldTag,
    ];

    /// Whether `all` keeps each kind's facts next to each other, and has a fact for each kind
    /// in [`Filtered::ALL`]. [`Facet::ALL`] is checked when it builds:
    ///
    /// ```compile_fail
    /// use splat_content::content::creature_filter::Facet;
    /// // A creature fact after a spell fact: the creature menu would hold the spell's facts.
    /// const _: () = assert!(Facet::grouped(&[Facet::Habitat, Facet::SpellLevel, Facet::Rarity, Facet::Type]));
    /// ```
    /// The same facts, each kind together, build, and each kind's menu (`Filtered::facets`)
    /// holds that kind's facts only:
    /// ```
    /// use splat_content::content::creature_filter::{Facet, Filtered};
    /// const _: () = assert!(Facet::grouped(&[Facet::Habitat, Facet::Type, Facet::SpellLevel, Facet::Rarity]));
    /// for kind in Filtered::ALL {
    ///     let menu = kind.facets();
    ///     assert!(!menu.is_empty() && menu.iter().all(|facet| facet.filtered() == kind));
    /// }
    /// ```
    pub const fn grouped(all: &[Facet]) -> bool {
        // Where a kind's facts start, none of that kind came before.
        let mut at = 1;
        while at < all.len() {
            let kind = all[at].filtered() as u8;
            if kind != all[at - 1].filtered() as u8 {
                let mut before = 0;
                while before < at {
                    if all[before].filtered() as u8 == kind {
                        return false;
                    }
                    before += 1;
                }
            }
            at += 1;
        }
        let mut kind = 0;
        while kind < Filtered::ALL.len() {
            let mut at = 0;
            while at < all.len() && all[at].filtered() as u8 != Filtered::ALL[kind] as u8 {
                at += 1;
            }
            if at == all.len() {
                return false;
            }
            kind += 1;
        }
        true
    }

    /// The kind of entry that has this fact. [`Facet::ALL`] keeps each kind's facts together.
    pub const fn filtered(self) -> Filtered {
        match self {
            Facet::Habitat
            | Facet::Type
            | Facet::Size
            | Facet::Alignment
            | Facet::Challenge
            | Facet::Movement
            | Facet::Senses
            | Facet::Languages
            | Facet::Resistances
            | Facet::Immunities
            | Facet::Vulnerabilities => Filtered::Creature,
            Facet::SpellLevel | Facet::SpellClass => Filtered::Spell,
            Facet::Rarity => Filtered::Item,
            Facet::WorldType | Facet::WorldStatus | Facet::WorldTag => Filtered::World,
        }
    }

    /// The one field that holds this fact (its group and key), for the kinds whose facts are
    /// plain fields. A creature's facts come from its printed Stat block (`Facets::of`).
    fn field(self) -> Option<(&'static str, &'static str)> {
        match self {
            Facet::SpellLevel => Some(("splat_spell", "level")),
            Facet::SpellClass => Some(("splat_spell", "classes")),
            Facet::Rarity => Some(("splat_item", "rarity")),
            Facet::Habitat
            | Facet::Type
            | Facet::Size
            | Facet::Alignment
            | Facet::Challenge
            | Facet::Movement
            | Facet::Senses
            | Facet::Languages
            | Facet::Resistances
            | Facet::Immunities
            | Facet::Vulnerabilities
            | Facet::WorldType
            | Facet::WorldStatus
            | Facet::WorldTag => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Facet::Habitat => "Habitat",
            Facet::Type => "Type",
            Facet::Size => "Size",
            Facet::Alignment => "Alignment",
            Facet::Challenge => "Challenge",
            Facet::Movement => "Movement",
            Facet::Senses => "Senses",
            Facet::Languages => "Languages",
            Facet::Resistances => "Resistances",
            Facet::Immunities => "Immunities",
            Facet::Vulnerabilities => "Vulnerabilities",
            Facet::SpellLevel => "Level",
            Facet::SpellClass => "Class",
            Facet::Rarity => "Rarity",
            Facet::WorldType => "Type",
            Facet::WorldStatus => "Status",
            Facet::WorldTag => "Tag",
        }
    }

    /// The words that name this fact in a search, such as `habitat:forest`.
    fn search_names(self) -> &'static [&'static str] {
        match self {
            Facet::Habitat => &["habitat", "environment", "env", "terrain"],
            Facet::Type => &["type"],
            Facet::Size => &["size"],
            Facet::Alignment => &["alignment", "align"],
            Facet::Challenge => &["cr", "challenge"],
            Facet::Movement => &["speed", "movement", "move"],
            Facet::Senses => &["senses", "sense"],
            Facet::Languages => &["languages", "language", "lang"],
            Facet::Resistances => &["resistances", "resistance", "resists", "resist"],
            Facet::Immunities => &["immunities", "immunity", "immune"],
            Facet::Vulnerabilities => &["vulnerabilities", "vulnerability", "vulnerable", "vuln"],
            Facet::SpellLevel => &["level", "lvl"],
            Facet::SpellClass => &["class", "classes"],
            Facet::Rarity => &["rarity"],
            // The World list's filter has no search words of its own.
            Facet::WorldType | Facet::WorldStatus | Facet::WorldTag => &[],
        }
    }

    fn named(word: &str) -> Option<Facet> {
        Facet::ALL
            .into_iter()
            .find(|facet| facet.search_names().contains(&word))
    }
}

const _: () = assert!(
    Facet::grouped(&Facet::ALL),
    "the facts of a kind are apart in Facet::ALL"
);

const SIZES: [&str; 6] = ["Tiny", "Small", "Medium", "Large", "Huge", "Gargantuan"];
const TYPES: [&str; 14] = [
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
const DEFENCES: [&str; 27] = [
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
/// Item rarities in the order the books rank them, as the filter shows them.
const RARITIES: [&str; 8] = [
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
/// A creature of any habitat is found under every habitat.
pub const ANY_HABITAT: &str = "Any";

/// The facts of one creature, as display words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    values: Vec<(Facet, String)>,
    /// Type tags, such as Devil, which a search can find but the filter does not list.
    tags: Vec<String>,
    challenge: Option<f64>,
}

impl Facets {
    /// Facts the caller read itself, such as a World note's type, status and tags. An empty
    /// value and a second copy of one are left out.
    pub fn from_values(values: impl IntoIterator<Item = (Facet, String)>) -> Facets {
        let mut facets = Facets::default();
        for (facet, value) in values {
            facets.add(facet, value);
        }
        facets
    }

    /// The facts of a creature, spell or item entry, or none for any other kind of entry.
    pub fn of(entry: &Entry) -> Option<Facets> {
        match Filtered::of_kind(&entry.kind)? {
            Filtered::Creature => Some(Facets::of_creature(entry)),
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

    fn of_creature(entry: &Entry) -> Facets {
        let creature = entry.fields.get("splat_creature");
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
        facets.add_known(Facet::Size, size, &SIZES);
        let kind = text("type_options_text").or(text("type")).unwrap_or("");
        facets.add_known(Facet::Type, kind.split(" (").next().unwrap_or(kind), &TYPES);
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
        for defence in defences(entry) {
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

    /// Every value and type tag, as a search's plain words look in them (`Query::words_in`).
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.values
            .iter()
            .map(|(_, value)| value.as_str())
            .chain(self.tags.iter().map(String::as_str))
    }

    fn has(&self, facet: Facet, value: &str) -> bool {
        self.values(facet).any(|v| v.eq_ignore_ascii_case(value))
            || (facet == Facet::Habitat && self.values(facet).any(|v| v == ANY_HABITAT))
    }

    /// A word from a search, found in any fact. `fire` finds fire immunity and the
    /// Elemental Plane of Fire.
    fn mentions(&self, word: &str) -> bool {
        self.values
            .iter()
            .map(|(_, v)| v)
            .chain(&self.tags)
            .any(|v| v.to_lowercase().contains(word))
    }

    fn add(&mut self, facet: Facet, value: String) {
        if !value.is_empty() && !self.has_exact(facet, &value) {
            self.values.push((facet, value));
        }
    }

    fn has_exact(&self, facet: Facet, value: &str) -> bool {
        self.values.iter().any(|(f, v)| *f == facet && v == value)
    }

    /// Each known word that the text names, such as `Large or Medium`.
    fn add_known(&mut self, facet: Facet, text: &str, known: &[&str]) {
        self.add_words(facet, text, known);
    }

    fn add_words(&mut self, facet: Facet, text: &str, known: &[&str]) {
        let words: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .collect();
        for word in known {
            if words.iter().any(|w| *w == word.to_lowercase()) {
                self.add(facet, (*word).to_owned());
            }
        }
    }
}

/// One piece of a creature's resistances, immunities or vulnerabilities: the damage type or
/// condition it names, and the words that limit it, if any (`from magic weapons`). A defence
/// with a limit holds only when its words do: the run shows them and never one number as
/// fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defence {
    pub facet: Facet,
    pub kind: &'static str,
    pub limit: Option<String>,
}

impl Defence {
    /// Whether it names a type of damage, not a condition.
    pub fn damage(&self) -> bool {
        DEFENCES[..13].contains(&self.kind)
    }
}

/// A creature's defences, the one reader of them: the filters list them (`Facets::of`), and
/// the run shows them against typed damage. Groups are split by `;` and pieces by `,`; each
/// piece's first word names its type, and the words after it limit it. A piece with no words
/// of its own takes its group's last words: in `Bludgeoning, Piercing, and Slashing from
/// nonmagical attacks` all three are limited.
pub fn defences(entry: &Entry) -> Vec<Defence> {
    let creature = entry.fields.get("splat_creature");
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
                let known = DEFENCES.into_iter().find(|known| {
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

/// A field's value as the filter shows it: a spell's level 0 is `Cantrip`, a list gives each of
/// its values, and `very_rare` is `Very Rare`.
fn field_words(facet: Facet, value: Option<&Value>) -> Vec<String> {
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

/// `1/4` is 0.25. A creature without a number has no challenge.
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

/// Pieces between separators that are outside parentheses.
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

/// `Forest, Planar (Abyss, Nine Hells)` is Forest, Planar (Abyss) and Planar (Nine Hells).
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

/// Language names from a printed Languages line. Telepathy counts as one language.
/// `Understands Common and Draconic but can’t speak` names Common and Draconic.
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

/// The chosen values for each fact, and a challenge range.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub chosen: BTreeMap<Facet, BTreeSet<String>>,
    pub challenge: (Option<f64>, Option<f64>),
}

impl Filter {
    /// The kinds of entry whose facts are chosen, in [`Filtered::ALL`]'s order: a challenge
    /// range is a creature's.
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
        self.chosen.values().all(BTreeSet::is_empty)
            && self.challenge.0.is_none()
            && self.challenge.1.is_none()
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

    /// The part of the filter that names one of `facets`: what a list of one kind applies and
    /// its bar shows. The challenge range goes with [`Facet::Challenge`].
    pub fn part(&self, facets: &[Facet]) -> Filter {
        Filter {
            chosen: self
                .chosen
                .iter()
                .filter(|(facet, _)| facets.contains(facet))
                .map(|(facet, values)| (*facet, values.clone()))
                .collect(),
            challenge: if facets.contains(&Facet::Challenge) {
                self.challenge
            } else {
                (None, None)
            },
        }
    }

    /// The bar of `facets` changed its part to `part`: the other facts keep their values, for
    /// when the DM goes back to their kind.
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

    /// One of the chosen values for each fact, and a challenge in range.
    pub fn matches(&self, facets: &Facets) -> bool {
        self.chosen
            .iter()
            .all(|(facet, values)| values.iter().any(|v| facets.has(*facet, v)))
            && in_range(facets.challenge, self.challenge)
    }

    /// The filter grown to let in an entry with `facets`: each fact the entry fails takes the
    /// entry's own values too, or goes when the entry has none; a challenge range it is out of
    /// goes. An entry the filter keeps leaves it as it is.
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

/// Each fact's values among some creatures, with how many have each (`choices`).
pub type Choices = BTreeMap<Facet, Vec<(String, usize)>>;

/// The values that a set of creatures has, with how many creatures have each.
/// Challenge values sort by number; others alphabetically.
pub fn choices<'a>(creatures: impl IntoIterator<Item = &'a Facets>) -> Choices {
    let mut counts = Counts::default();
    for facets in creatures {
        counts.add(facets, true);
    }
    counts.choices()
}

/// Each fact's values with how many entries have each: kept and changed one entry at a time
/// (`add`), and sorted into the menu's [`Choices`] (`choices`) only when asked.
#[derive(Clone, Debug, Default)]
pub struct Counts(BTreeMap<Facet, BTreeMap<String, usize>>);

impl Counts {
    /// Count an entry's facts in (`add`) or out.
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

    /// The menu's choices: challenge values by number, sizes and rarities in their order,
    /// spell levels from Cantrip, others alphabetically.
    pub fn choices(&self) -> Choices {
        self.0
            .iter()
            .map(|(facet, values)| (*facet, values))
            .map(|(facet, values)| {
                let mut values: Vec<_> = values.iter().map(|(v, n)| (v.clone(), *n)).collect();
                match facet {
                    Facet::Challenge => values.sort_by(|a, b| {
                        challenge_value(&a.0)
                            .partial_cmp(&challenge_value(&b.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    }),
                    Facet::Size => values.sort_by_key(|(v, _)| SIZES.iter().position(|s| s == v)),
                    // Cantrip first, then by number.
                    Facet::SpellLevel => {
                        values.sort_by_key(|(v, _)| (v != "Cantrip", v.parse::<u32>().ok()));
                    }
                    Facet::Rarity => values.sort_by_key(|(v, _)| {
                        RARITIES
                            .iter()
                            .position(|r| r == v)
                            .unwrap_or(RARITIES.len())
                    }),
                    _ => {}
                }
                (facet, values)
            })
            .collect()
    }
}

/// Search text: plain words and `fact:value` terms, such as `dragon habitat:coastal cr:5-10`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// The plain words, lowercase and joined by single spaces.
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

    /// Terms that only an entry with facts (a creature, spell or item) can satisfy.
    pub fn names_facts(&self) -> bool {
        !self.terms.is_empty() || self.challenge != (None, None)
    }

    /// Every term is in its fact, and every plain word is in the name or a fact.
    /// The caller decides how a name alone matches; this checks the facts.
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

    /// Each plain word is in the name or in a fact.
    pub fn words_in(&self, name: &str, facets: &Facets) -> bool {
        let name = name.to_lowercase();
        self.words
            .split(' ')
            .filter(|w| !w.is_empty())
            .all(|word| name.contains(word) || facets.mentions(word))
    }
}

/// The creatures of a list by their facts, so a filter or a search's fact terms read only the
/// creatures of the one fact that names the fewest, never every creature. A creature is a
/// document number, as the caller gives it.
///
/// What it gives is a superset of the creatures that [`Filter::matches`] or
/// [`Query::matches_facts`] keeps: the caller tests each with that rule, so the rule stays the
/// one answer.
#[derive(Clone, Default)]
pub struct FactIndex {
    /// Each fact's different values, as the creatures have them, with the value in lower case
    /// and its creatures.
    values: BTreeMap<Facet, Vec<Posted>>,
    /// The type tags, the same way.
    tags: Vec<Posted>,
    /// The creatures with a challenge, by their challenge value (`-0` as `0`), and the values.
    by_challenge: Vec<u32>,
    challenges: Vec<f64>,
}

/// A value, in lower case too, and the creatures that have it, each once. A fact's list is in
/// the order of `key` (the value in ASCII lower case, the one rule [`Facets::has`] matches by),
/// then `value`, so a chosen value's spellings are found by a binary search.
#[derive(Clone)]
struct Posted {
    key: String,
    value: String,
    lower: String,
    creatures: Vec<u32>,
}

impl Posted {
    fn new(value: &str, creatures: Vec<u32>) -> Self {
        Posted {
            key: value.to_ascii_lowercase(),
            value: value.to_owned(),
            lower: value.to_lowercase(),
            creatures,
        }
    }

    /// Where `value` goes in a list in this order.
    fn order(&self, key: &str, value: &str) -> std::cmp::Ordering {
        (self.key.as_str(), self.value.as_str()).cmp(&(key, value))
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Fact values a filter's look-up visited, for a check that it costs no walk of the values.
    pub static FACT_VALUES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub use crate::matching::Postings;

/// `creature` in the creatures of `value` in `list` (sorted by value), with a new value in its
/// sorted place.
fn post(list: &mut Vec<Posted>, value: &str, creature: u32) {
    let key = value.to_ascii_lowercase();
    let creatures = match list.binary_search_by(|posted| posted.order(&key, value)) {
        Ok(at) => &mut list[at].creatures,
        Err(at) => {
            list.insert(at, Posted::new(value, Vec::new()));
            &mut list[at].creatures
        }
    };
    if let Err(at) = creatures.binary_search(&creature) {
        creatures.insert(at, creature);
    }
}

/// `creature` out of the creatures of `value` in `list`.
fn unpost(list: &mut [Posted], value: &str, creature: u32) {
    let key = value.to_ascii_lowercase();
    if let Ok(at) = list.binary_search_by(|posted| posted.order(&key, value))
        && let Ok(place) = list[at].creatures.binary_search(&creature)
    {
        list[at].creatures.remove(place);
    }
}

/// A challenge value as the index sorts it: `-0` and `0` are one value, as `>=` and `<=` see
/// them.
fn challenge_key(value: f64) -> f64 {
    value + 0.0
}

impl FactIndex {
    /// The index of `creatures`: each one's number and facts.
    pub fn new<'a>(creatures: impl IntoIterator<Item = (u32, &'a Facets)>) -> Self {
        let mut values: BTreeMap<(Facet, &str), Vec<u32>> = BTreeMap::new();
        let mut tags: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        let mut challenges: Vec<(f64, u32)> = Vec::new();
        let post = |list: &mut Vec<u32>, creature: u32| {
            if list.last() != Some(&creature) {
                list.push(creature);
            }
        };
        for (creature, facets) in creatures {
            for (facet, value) in &facets.values {
                post(values.entry((*facet, value)).or_default(), creature);
            }
            for tag in &facets.tags {
                post(tags.entry(tag).or_default(), creature);
            }
            if let Some(value) = facets.challenge {
                challenges.push((challenge_key(value), creature));
            }
        }
        let mut by_fact: BTreeMap<Facet, Vec<Posted>> = BTreeMap::new();
        for ((facet, value), creatures) in values {
            by_fact
                .entry(facet)
                .or_default()
                .push(Posted::new(value, creatures));
        }
        let in_order = |list: &mut Vec<Posted>| {
            list.sort_by(|a, b| a.order(&b.key, &b.value));
        };
        by_fact.values_mut().for_each(in_order);
        challenges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let (challenges, by_challenge) = challenges.into_iter().unzip();
        Self {
            values: by_fact,
            tags: {
                let mut tags: Vec<Posted> = tags
                    .into_iter()
                    .map(|(tag, creatures)| Posted::new(tag, creatures))
                    .collect();
                in_order(&mut tags);
                tags
            },
            by_challenge,
            challenges,
        }
    }

    /// Creature `creature`'s facts change from `old` to `new` (None: it is no creature, or
    /// not any more): only its own postings change. A value no creature has any longer keeps its
    /// place with no creatures, so the index stays a superset.
    pub fn apply(&mut self, creature: u32, old: Option<&Facets>, new: Option<&Facets>) {
        let empty = Facets {
            values: Vec::new(),
            tags: Vec::new(),
            challenge: None,
        };
        let (old, new) = (old.unwrap_or(&empty), new.unwrap_or(&empty));
        for (facet, value) in &old.values {
            if !new.values.contains(&(*facet, value.clone()))
                && let Some(list) = self.values.get_mut(facet)
            {
                unpost(list, value, creature);
            }
        }
        for (facet, value) in &new.values {
            if !old.values.contains(&(*facet, value.clone())) {
                post(self.values.entry(*facet).or_default(), value, creature);
            }
        }
        for tag in old.tags.iter().filter(|tag| !new.tags.contains(tag)) {
            unpost(&mut self.tags, tag, creature);
        }
        for tag in new.tags.iter().filter(|tag| !old.tags.contains(tag)) {
            post(&mut self.tags, tag, creature);
        }
        let place = |challenges: &[f64], by_challenge: &[u32], key: f64| {
            let from = challenges.partition_point(|value| value.total_cmp(&key).is_lt());
            let to =
                from + challenges[from..].partition_point(|value| value.total_cmp(&key).is_le());
            from + by_challenge[from..to].partition_point(|&other| other < creature)
        };
        if let Some(value) = old.challenge {
            let key = challenge_key(value);
            let at = place(&self.challenges, &self.by_challenge, key);
            if self.by_challenge.get(at) == Some(&creature) {
                self.challenges.remove(at);
                self.by_challenge.remove(at);
            }
        }
        if let Some(value) = new.challenge {
            let key = challenge_key(value);
            let at = place(&self.challenges, &self.by_challenge, key);
            self.challenges.insert(at, key);
            self.by_challenge.insert(at, creature);
        }
    }

    /// The creatures with a challenge in `range`, or None for no range.
    fn in_challenge(&self, (low, high): (Option<f64>, Option<f64>)) -> Option<Postings<'_>> {
        if low.is_none() && high.is_none() {
            return None;
        }
        let from = low.map_or(0, |low| {
            self.challenges
                .partition_point(|value| value.total_cmp(&challenge_key(low)).is_lt())
        });
        let to = high.map_or(self.challenges.len(), |high| {
            self.challenges
                .partition_point(|value| value.total_cmp(&challenge_key(high)).is_le())
        });
        Some(Postings::unordered(&self.by_challenge[from..to.max(from)]))
    }

    /// The values of `facet` that `keep` takes, with Any for a habitat: a creature of any
    /// habitat is under every habitat.
    fn of_fact(&self, facet: Facet, keep: impl Fn(&Posted) -> bool) -> Vec<&[u32]> {
        self.values
            .get(&facet)
            .into_iter()
            .flatten()
            .filter(|posted| {
                keep(posted) || (facet == Facet::Habitat && posted.value == ANY_HABITAT)
            })
            .map(|posted| posted.creatures.as_slice())
            .collect()
    }

    /// The creatures of the filter's narrowest fact: those with one of its chosen values, or a
    /// challenge in its range. None when the filter chooses nothing.
    /// Each fact value with its creatures, in order, and the creatures by challenge: what the
    /// index finds, apart from how it keeps it (a value no creature has any longer is left out).
    #[cfg(any(test, feature = "test-support"))]
    pub fn postings(&self) -> Vec<(String, String, Vec<u32>)> {
        let mut found: Vec<(String, String, Vec<u32>)> = self
            .values
            .iter()
            .flat_map(|(facet, list)| {
                list.iter()
                    .map(move |posted| (format!("{facet:?}"), posted))
            })
            .chain(self.tags.iter().map(|posted| ("tags".to_owned(), posted)))
            .filter(|(_, posted)| !posted.creatures.is_empty())
            .map(|(facet, posted)| (facet, posted.value.clone(), posted.creatures.clone()))
            .collect();
        found.push((
            "challenge".to_owned(),
            format!("{:?}", self.challenges),
            self.by_challenge.clone(),
        ));
        found
    }

    pub fn filter_candidates(&self, filter: &Filter) -> Option<Postings<'_>> {
        filter
            .chosen
            .iter()
            .map(|(facet, chosen)| {
                let list = self.values.get(facet).map_or(&[][..], Vec::as_slice);
                let mut lists: Vec<&[u32]> = Vec::new();
                // Each chosen value's spellings, found by its key (`Facets::has`'s rule).
                for value in chosen
                    .iter()
                    .map(String::as_str)
                    .chain((*facet == Facet::Habitat).then_some(ANY_HABITAT))
                {
                    let key = value.to_ascii_lowercase();
                    let from = list.partition_point(|posted| posted.key < key);
                    let to = from + list[from..].partition_point(|posted| posted.key == key);
                    #[cfg(any(test, feature = "test-support"))]
                    FACT_VALUES_READ.with(|read| read.set(read.get() + (to - from)));
                    lists.extend(
                        list[from..to]
                            .iter()
                            .map(|posted| posted.creatures.as_slice()),
                    );
                }
                Postings::new(lists)
            })
            .chain(self.in_challenge(filter.challenge))
            .min_by_key(Postings::bound)
    }

    /// The creatures of the search's narrowest fact term: those with a value of its fact that
    /// holds the term (a type tag too, for a type), or a challenge in its range. None when the
    /// search names no fact.
    pub fn term_candidates(&self, query: &Query) -> Option<Postings<'_>> {
        query
            .terms
            .iter()
            .map(|(facet, term)| {
                let mut lists = self.of_fact(*facet, |posted| posted.lower.contains(term.as_str()));
                if *facet == Facet::Type {
                    lists.extend(
                        self.tags
                            .iter()
                            .filter(|posted| posted.lower.contains(term.as_str()))
                            .map(|posted| posted.creatures.as_slice()),
                    );
                }
                Postings::new(lists)
            })
            .chain(self.in_challenge(query.challenge))
            .min_by_key(Postings::bound)
    }
}

/// Whitespace-separated tokens. Double quotes keep spaces: `habitat:"nine hells"`.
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

/// `5`, `1/4`, `5-10`, `5+` and `-2` (2 or less).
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
    fn printed_lists_name_only_their_values() {
        let fields = "| Size | Medium |\n| Type | Fiend (Devil) |\n| Alignment | Lawful Evil |\n| Speed | 30 ft., Fly 40 ft. (hover) |\n| Challenge | 1/4 (XP 50; PB +2) |\n| Languages | Understands Common and Draconic but can’t speak |\n| Resistances | Cold; Piercing damage from weapons wielded by creatures under the effect of a Bless spell |\n| Immunities | Fire, Poison; Charmed (except from its vampire master), Poisoned |\n| Habitat | Forest, Planar (Abyss, Nine Hells) |\n| Vulnerabilities | Thunder; Bludgeoning, Piercing, and Slashing from nonmagical attacks |";
        let facets = creature(fields);
        let values = |facet| facets.values(facet).collect::<Vec<_>>();
        assert_eq!(values(Facet::Movement), ["Fly", "Hover"]);
        assert_eq!(values(Facet::Languages), ["Common", "Draconic"]);
        assert_eq!(values(Facet::Resistances), ["Cold", "Piercing"]);
        assert_eq!(
            values(Facet::Immunities),
            ["Fire", "Poison", "Charmed", "Poisoned"]
        );
        assert_eq!(
            values(Facet::Habitat),
            ["Forest", "Planar (Abyss)", "Planar (Nine Hells)"]
        );
        assert_eq!(
            values(Facet::Vulnerabilities),
            ["Thunder", "Bludgeoning", "Piercing", "Slashing"]
        );
        assert_eq!(facets.challenge(), Some(0.25));
        assert!(Query::parse("type:devil").matches_facts(&facets));
        // The run reads the same pieces, each with the words that limit it: a piece with
        // none of its own takes its group's.
        let limits: Vec<(&str, Option<String>)> = defences(&entry(fields))
            .into_iter()
            .map(|defence| (defence.kind, defence.limit))
            .collect();
        let bless = "from weapons wielded by creatures under the effect of a bless spell";
        let nonmagical = Some("from nonmagical attacks".to_owned());
        assert_eq!(
            limits,
            [
                ("Cold", None),
                ("Piercing", Some(bless.to_owned())),
                ("Fire", None),
                ("Poison", None),
                (
                    "Charmed",
                    Some("(except from its vampire master)".to_owned())
                ),
                ("Poisoned", None),
                ("Thunder", None),
                ("Bludgeoning", nonmagical.clone()),
                ("Piercing", nonmagical.clone()),
                ("Slashing", nonmagical),
            ]
        );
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

    /// A spell's level and classes and an item's rarity are facts of their own kind, read from
    /// their fields; a list of one kind filters by its own part of the filter only.
    #[test]
    fn spells_and_items_have_facts_of_their_kind() {
        let entry = |kind: &str, table: &str, rows: &str| {
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: 4c1f0b2e-9d3a-5e71-8b6c-2a4f8e0d1c37\nsplat_kind: {kind}\nsplat_name: Test\n---\n\n# Test\n\n## {table}\n\n| Field | Value |\n| --- | --- |\n{rows}\n"
            );
            Facets::of(&Entry::parse("test.md", &text).expect("entry parses")).expect("facts")
        };
        let spell = entry(
            "spell",
            "Spell",
            "| Level | 3 |\n| School | Evocation |\n| Classes | Ranger, Wizard |",
        );
        let cantrip = entry(
            "spell",
            "Spell",
            "| Level | Cantrip |\n| School | Evocation |",
        );
        let item = entry(
            "item",
            "Item",
            "| Type | Wondrous Item |\n| Rarity | Very Rare |",
        );
        fn values(facets: &Facets, facet: Facet) -> Vec<&str> {
            facets.values(facet).collect()
        }
        assert_eq!(values(&spell, Facet::SpellLevel), ["3"]);
        assert_eq!(values(&spell, Facet::SpellClass), ["Ranger", "Wizard"]);
        assert_eq!(values(&cantrip, Facet::SpellLevel), ["Cantrip"]);
        assert_eq!(values(&item, Facet::Rarity), ["Very Rare"]);
        assert!(Query::parse("level:3 class:ranger").matches_facts(&spell));
        assert!(!Query::parse("class:ranger").matches_facts(&cantrip));
        assert!(Query::parse("rarity:\"very rare\"").matches_facts(&item));
        let levels = choices([&spell, &cantrip]);
        assert_eq!(
            levels[&Facet::SpellLevel],
            [("Cantrip".to_owned(), 1), ("3".to_owned(), 1)]
        );

        // Each kind owns its facts: the slice the menu reads (`Filtered::facets`) holds that
        // kind's facts and no other's (`Facet::grouped` checks the list, not the cut).
        for filtered in Filtered::ALL {
            let facets = filtered.facets();
            assert!(!facets.is_empty());
            assert!(facets.iter().all(|facet| facet.filtered() == filtered));
        }
        let mut filter = Filter::default();
        filter.toggle(Facet::Type, "Beast");
        filter.challenge = (Some(1.0), None);
        filter.toggle(Facet::SpellLevel, "3");
        let spells = Filtered::Spell.facets();
        let part = filter.part(spells);
        assert!(part.matches(&spell) && !part.matches(&cantrip));
        assert_eq!(
            part.count(),
            1,
            "the creature facts are not in the spells' part"
        );
        // The spells' bar clears its part: the creature facts stay.
        filter.set_part(spells, Filter::default());
        assert!(!filter.is_chosen(Facet::SpellLevel, "3"));
        assert!(filter.is_chosen(Facet::Type, "Beast"));
        assert_eq!(filter.part(Filtered::Creature.facets()).count(), 2);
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
    fn every_builtin_creature_has_its_core_facts() {
        let entries = crate::content::definitions::entries().expect("built-in definitions");
        let of = |kind: &str| -> Vec<Facets> {
            entries
                .iter()
                .filter(|entry| entry.kind == kind)
                .filter_map(Facets::of)
                .collect()
        };
        let creatures = of("creature");
        assert_eq!(creatures.len(), 336);
        // Every built-in spell has its level and a class, and each magic item its rarity.
        let spells = of("spell");
        assert!(spells.len() > 300, "{} spells", spells.len());
        for facet in [Facet::SpellLevel, Facet::SpellClass] {
            let without = spells.iter().filter(|s| s.values(facet).next().is_none());
            assert_eq!(without.count(), 0, "spells without {}", facet.label());
        }
        let rarities = choices(&of("item"));
        assert_eq!(
            rarities[&Facet::Rarity]
                .iter()
                .map(|(rarity, _)| rarity.as_str())
                .collect::<Vec<_>>(),
            [
                "Common",
                "Uncommon",
                "Rare",
                "Very Rare",
                "Legendary",
                "Artifact",
                "Varies"
            ],
        );
        for (facet, least) in [
            (Facet::Size, 336),
            (Facet::Type, 336),
            (Facet::Alignment, 336),
            (Facet::Habitat, 330),
        ] {
            let with = creatures
                .iter()
                .filter(|c| c.values(facet).next().is_some())
                .count();
            assert!(with >= least, "{} on {with} creatures", facet.label());
        }
        if std::env::var_os("SPLAT_PRINT_FACETS").is_some() {
            for (facet, values) in choices(&creatures) {
                println!("{}: {values:?}", facet.label());
            }
        }
    }

    #[test]
    fn choices_count_creatures_and_sort_challenge_by_number() {
        let low = creature("| Size | Tiny |\n| Challenge | 1/2 (XP 100; PB +2) |");
        let high = aboleth();
        let choices = choices([&high, &low]);
        assert_eq!(
            choices[&Facet::Challenge],
            [("1/2".to_owned(), 1), ("10".to_owned(), 1)]
        );
        assert_eq!(
            choices[&Facet::Size],
            [("Tiny".to_owned(), 1), ("Large".to_owned(), 1)]
        );
    }
}
