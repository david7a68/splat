//! The facts of a creature, a spell or an item that its row shows and that the list sorts by.
use super::presentation::{Section, kind_word};
use splat::content::{
    Entry,
    creature_filter::{Facet, Facets, Filtered},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
    Armor,
    Hits,
    Of(Facet),
}
use Fact::{Armor, Hits, Of};

impl Fact {
    /// The facts of a kind, the ones to choose by first: a narrow list shows only those.
    pub fn of(kind: Filtered) -> &'static [Fact] {
        use Facet::*;
        match kind {
            Filtered::Creature => &[Of(Challenge), Armor, Hits, Of(Type), Of(Size), Of(Habitat)],
            Filtered::Spell => &[
                Of(SpellLevel),
                Of(School),
                Of(Concentration),
                Of(Ritual),
                Of(CastingTime),
                Of(SpellClass),
            ],
            Filtered::Item => &[Of(ItemType), Of(Rarity), Of(Attunement)],
            Filtered::World => &[],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Armor => "AC",
            Hits => "Max HP",
            Of(Facet::Challenge) => "CR",
            Of(facet) => facet.label(),
        }
    }

    pub fn is_number(self) -> bool {
        matches!(self, Armor | Hits | Of(Facet::Challenge))
    }

    /// Words that a column of this fact has room for.
    pub fn widest(self) -> &'static str {
        match self {
            Armor | Hits | Of(Facet::Challenge) => "999",
            Of(Facet::Type) => "Monstrosity",
            Of(Facet::Size) => "Small, Medium",
            Of(Facet::Habitat) => "Grassland, Mountain, Underdark",
            Of(Facet::School) => "Transmutation",
            Of(Facet::CastingTime) => "Bonus Action",
            Of(Facet::SpellClass) => "Sorcerer, Warlock, Wizard",
            Of(Facet::ItemType) => "Adventuring Gear",
            Of(Facet::Rarity) => "Uncommon",
            Of(Facet::SpellLevel) => "Cantrip",
            Of(_) => "Yes",
        }
    }

    fn value(self, entry: &Entry, facets: &Facets) -> Option<String> {
        let stat = |key| entry.fields.stat(key).map(|value| value.to_string());
        match self {
            Armor => stat("armor_class"),
            Hits => stat("max_hp"),
            Of(facet) => {
                let values: Vec<_> = facets.values(facet).collect();
                (!values.is_empty()).then(|| values.join(", "))
            }
        }
    }

    /// The value in its column. Of a yes or no, only the `Yes` shows.
    pub(super) fn cell(self, entry: &Entry, facets: Option<&Facets>) -> Option<String> {
        self.value(entry, facets?).filter(|value| value != "No")
    }

    pub fn empty_cell(self) -> &'static str {
        match self {
            Of(Facet::Attunement | Facet::Concentration | Facet::Ritual) => "",
            _ => "—",
        }
    }

    /// The value in a line of facts, where no heading names it.
    fn words(self, value: String) -> Option<String> {
        Some(match self {
            Of(Facet::Attunement) if value == "Yes" => "Needs attunement".to_owned(),
            _ if value == "No" => return None,
            _ if value == "Yes" => self.label().to_owned(),
            Of(Facet::SpellLevel) if value != "Cantrip" => format!("Level {value}"),
            fact if fact.is_number() => format!("{} {value}", self.label()),
            _ => value,
        })
    }

    /// Where the entry stands in a list sorted by this fact.
    pub(super) fn rank(self, entry: &Entry, facets: &Facets) -> Option<(usize, String)> {
        let value = self.value(entry, facets)?;
        let rank = match self {
            Armor | Hits => value.parse().unwrap_or_default(),
            Of(facet) => facet.rank(facets.values(facet).next()?),
        };
        Some((rank, value))
    }
}

/// How many facts a line has: a longer one is cut before its end in every window.
pub const IN_LINE: usize = 5;

/// The facts that a list keeps when it gets narrower: the one that sorts it, then the first ones.
pub fn kept(facts: &[Fact], sorted: Option<Fact>) -> impl Iterator<Item = Fact> {
    let others = facts
        .iter()
        .copied()
        .filter(move |fact| sorted != Some(*fact));
    sorted.into_iter().chain(others)
}

/// `CR 3 · AC 15 · Max HP 52 · Monstrosity · Large`, after the kind when `named`, and the facts that the
/// line has no room for.
pub(super) fn line(
    entry: &Entry,
    facets: &Facets,
    named: bool,
    sorted: Option<Fact>,
    armor: Option<&str>,
) -> Option<(Vec<String>, String)> {
    let kind = Section::for_entry(entry).filtered()?;
    let words = |fact: Fact| match (fact, armor) {
        (Armor, Some(both)) => Some(both.to_owned()),
        _ => fact.words(fact.value(entry, facets)?),
    };
    let mut all = kept(Fact::of(kind), sorted);
    let mut facts: Vec<_> = all.by_ref().take(IN_LINE).filter_map(words).collect();
    let rest = all.filter_map(words).map(|fact| format!(" · {fact}"));
    let rest = rest.collect();
    if named || facts.is_empty() {
        let word = facets.values(Facet::ItemKind).next();
        facts.insert(
            0,
            word.map_or_else(|| kind_word(&entry.kind), str::to_owned),
        );
    }
    Some((facts, rest))
}

/// The order of a list. `by` is empty for the name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Sort {
    pub by: Option<Fact>,
    pub down: bool,
}

impl Sort {
    /// A press on a heading. The second one on the same heading turns the list around.
    pub fn press(self, by: Option<Fact>) -> Self {
        let down = self.by == by && !self.down;
        Self { by, down }
    }
}
