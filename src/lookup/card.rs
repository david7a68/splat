//! What a link's card says (`kit::link_card`): the object the link opens, its name and kind and
//! its main facts, read from the index (an entry's fields and a note's first line), never from a
//! new parse of its file. A link that opens nothing says why, in the Reader's words.
//!
//! The card finds its object with the same call a press on the link makes
//! (`ContentIndex::resolve_link` for a link written in a note, the entry's id for a row's link),
//! so the card and the press cannot name two objects.
use super::{ContentIndex, Item};
use crate::library::presentation;
use crate::world::Go;
use serde_yaml_ng::Value;
use uuid::Uuid;

/// A link that names more than one note: the Reader's words, on its card and over its choices.
pub const LINK_MANY: &str = "This link matches more than one note.";
/// A link that names nothing the campaign can open: the Reader's words, on its card.
pub const LINK_MISSING: &str = "Not found in this campaign.";

/// What a link opens, as the press on it finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A link written in a note (`[[name]]`, a bold name), with the note it is in: found by
    /// `ContentIndex::resolve_link`, the call the press makes.
    Written { target: String, from: Option<Uuid> },
    /// An entry or note the page already found, by its id (a World reader's value link).
    Entry(Uuid),
}

/// A link's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// The object the link opens.
    Object(Facts),
    /// More than one note has the link's name (`LINK_MANY`).
    Many,
    /// No note has the link's name (`LINK_MISSING`).
    Missing,
}

/// The object's name, its kind, its main facts (label and value) and its first line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub kind: String,
    pub facts: Vec<(String, String)>,
    pub line: String,
}

impl ContentIndex {
    /// The card of a link to `subject`: one look-up in the index, and the found item's own
    /// fields. `None` for a link the card has nothing to say about (a Timeline event's link).
    pub fn card(&self, subject: &Subject) -> Option<Card> {
        let at = match subject {
            Subject::Written { target, from } => match self.resolve_link(target, *from) {
                Go::Item(at, _) => at,
                Go::Many(_) => return Some(Card::Many),
                Go::Missing(_) => return Some(Card::Missing),
                Go::Timeline(_) | Go::Reload(_) | Go::Join(_) => return None,
            },
            // An entry this index does not hold (a Library entry of a package the campaign does
            // not see) has no card: the Library, not the campaign, opens it.
            Subject::Entry(id) => self.position(*id)?,
        };
        Some(Card::Object(self.facts_of(&self.items[at])))
    }

    fn facts_of(&self, item: &Item) -> Facts {
        let entry = &item.entry;
        let creature = entry.fields.get("splat_creature");
        let spell = entry.fields.get("splat_spell");
        let magic = entry.fields.get("splat_item");
        let (kind, facts) = if let Some(creature) = creature.filter(|_| entry.kind == "creature") {
            ("Creature".to_owned(), creature_facts(entry, creature))
        } else if let Some(spell) = spell {
            ("Spell".to_owned(), spell_facts(spell))
        } else if let Some(magic) = magic {
            let kind = if magic.get("rarity").is_some() {
                "Magic item"
            } else {
                "Item"
            };
            (kind.to_owned(), item_facts(magic))
        } else if item.in_world() {
            (
                crate::world::type_label(&crate::world::world_type(entry)),
                Vec::new(),
            )
        } else if item.note_role() == Some(crate::world::Role::Session) {
            ("Session".to_owned(), Vec::new())
        } else {
            (presentation::kind_word(&entry.kind), Vec::new())
        };
        Facts {
            name: self.name_of(item).to_owned(),
            kind,
            facts,
            line: item.summary().to_owned(),
        }
    }
}

/// A value's words, or nothing for a blank one.
fn shown(value: Option<&Value>) -> Option<String> {
    let value = value.filter(|value| !crate::library::reader::blank(value))?;
    Some(crate::library::reader::display_value(value))
}

/// A stat's number (`splat_stats.<name>.value`) with its unit.
fn stat(entry: &splat::content::Entry, name: &str) -> Option<String> {
    let stat = entry.fields.get("splat_stats")?.get(name)?;
    let value = shown(stat.get("value"))?;
    Some(match shown(stat.get("unit")) {
        Some(unit) => format!("{value} {unit}"),
        None => value,
    })
}

/// CR, AC, HP and speed.
fn creature_facts(entry: &splat::content::Entry, creature: &Value) -> Vec<(String, String)> {
    let cr = presentation::challenge_text(entry)
        .and_then(|text| text.split_whitespace().next())
        .map(str::to_owned);
    let hp = stat(entry, "max_hp").or_else(|| shown(creature.get("hit_points_text")));
    let speed = shown(creature.get("movement_text")).or_else(|| stat(entry, "speed"));
    [
        ("CR", cr),
        ("AC", stat(entry, "armor_class")),
        ("HP", hp),
        ("Speed", speed),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label.to_owned(), value?)))
    .collect()
}

/// Level, school, casting time, range, duration and concentration.
fn spell_facts(spell: &Value) -> Vec<(String, String)> {
    let level = spell
        .get("level")
        .and_then(Value::as_u64)
        .map(|level| match level {
            0 => "Cantrip".to_owned(),
            level => level.to_string(),
        });
    let either = |a: &str, b: &str| shown(spell.get(a)).or_else(|| shown(spell.get(b)));
    let concentration = spell
        .get("concentration")
        .and_then(Value::as_bool)
        .map(|yes| if yes { "Yes" } else { "No" }.to_owned());
    [
        ("Level", level),
        (
            "School",
            shown(spell.get("school")).map(|school| presentation::book_case(&school)),
        ),
        ("Casting time", either("casting_time", "casting_time_text")),
        ("Range", either("range_text", "range")),
        ("Duration", either("duration", "duration_text")),
        ("Concentration", concentration),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some((label.to_owned(), value?)))
    .collect()
}

/// Kind and rarity.
fn item_facts(item: &Value) -> Vec<(String, String)> {
    let kind = shown(item.get("weapon_category")).or_else(|| shown(item.get("category")));
    [("Kind", kind), ("Rarity", shown(item.get("rarity")))]
        .into_iter()
        .filter_map(|(label, value)| Some((label.to_owned(), presentation::book_case(&value?))))
        .collect()
}
