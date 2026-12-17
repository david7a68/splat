//! Where a link goes, and what its card says (`kit::link_card`).
//!
//! A link's host finds its [`Destination`] once, by the rule its press follows: a note link by
//! the Obsidian rule (`note_link`), a bold name by its exact words (`bold_name`), a plan's or a
//! session note's link by its exact name among the searched entries (`exact_name`), a row's
//! link by the entry's id and file (`entry`). The press opens that value and the card shows it
//! (`card`): the two cannot name two objects. The card's facts are the index's: an entry's
//! fields and cached preview, never a new read of its file.
use super::{ContentIndex, Item};
use crate::library::presentation;
use crate::world::Go;
use serde_yaml_ng::Value;
use uuid::Uuid;

/// A link that names more than one note: the Reader's words, on its card and over its choices.
pub const LINK_MANY: &str = "This link matches more than one note.";
/// A link that names nothing the campaign can open: the Reader's words, on its card.
pub const LINK_MISSING: &str = "Not found in this campaign.";

/// The longest first line a card keeps, in characters; a longer one ends with `…`.
const FIRST_LINE: usize = 160;

/// Where a link goes, found once by its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// The campaign is still loading. Keep the file for relative links.
    Pending(PendingLink),
    /// One object: its id, its file, and the heading a note link names.
    Object {
        id: Uuid,
        path: String,
        heading: Option<String>,
    },
    /// More than one object: the choice is the DM's.
    Several {
        files: Vec<super::NoteFile>,
        words: String,
        heading: Option<String>,
    },
    /// Nothing: the words that named it.
    Nothing { words: String },
    /// A Timeline event's link.
    Timeline(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingLink {
    Note {
        target: String,
        from: Option<super::NoteFile>,
    },
    Relative {
        path: String,
        from: Option<super::NoteFile>,
    },
}

impl PendingLink {
    pub(crate) fn resolve(&self, index: &ContentIndex) -> Destination {
        match self {
            Self::Note { target, from } => index.note_link(target, from.as_ref()),
            Self::Relative { path, from } => {
                let from = from.as_ref();
                match index
                    .relative_link(path, from)
                    .map(|link| link.target(index))
                {
                    Some(Ok(note)) => index.note_link(&note, from),
                    Some(Err(words)) => Destination::Nothing { words },
                    None => Destination::Nothing {
                        words: path.clone(),
                    },
                }
            }
        }
    }
}

impl Destination {
    /// Keep the whole target, including any heading or Timeline event, until
    /// the campaign can resolve it by the usual note link rule.
    pub fn of_link(index: Option<&ContentIndex>, target: &str) -> Self {
        Self::from_note(index, target, None)
    }

    pub fn from_note(
        index: Option<&ContentIndex>,
        target: &str,
        from: Option<&super::NoteFile>,
    ) -> Self {
        match index {
            Some(index) => index.note_link(target, from),
            None if let Some(event) = splat::content::links::LinkText::of(target).event() => {
                Self::Timeline(event.to_owned())
            }
            None => Self::Pending(PendingLink::Note {
                target: target.to_owned(),
                from: from.cloned(),
            }),
        }
    }

    /// The one object, by its id.
    pub fn object(&self) -> Option<Uuid> {
        match self {
            Self::Object { id, .. } => Some(*id),
            _ => None,
        }
    }
}

/// A link's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// The object the link opens.
    Object(Facts),
    /// More than one object has the link's name (`LINK_MANY`).
    Many,
    /// No object has the link's name (`LINK_MISSING`).
    Missing,
}

/// The object's name, its kind, its main facts (label and value) and its first line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub kind: String,
    facts: Vec<(String, String)>,
    pub line: String,
    /// The entire spell description, including printed upgrades and tables.
    pub spell: Option<crate::library::reader::SpellDisplay>,
}

impl ContentIndex {
    pub(super) fn object_at(&self, at: usize, heading: Option<String>) -> Destination {
        let entry = &self.items[at].entry;
        Destination::Object {
            id: entry.id,
            path: entry.path.clone(),
            heading,
        }
    }

    fn several(&self, positions: &[usize], words: &str, heading: Option<String>) -> Destination {
        Destination::Several {
            heading,
            files: positions
                .iter()
                .map(|&at| super::NoteFile::of(&self.items[at].entry))
                .collect(),
            words: words.to_owned(),
        }
    }

    /// A note link (`[[target]]`) in the note `from`, by the Obsidian rule (`resolve_link`).
    pub fn note_link(&self, target: &str, from: Option<&super::NoteFile>) -> Destination {
        match self.resolve_link(target, from) {
            Go::Item(at, heading) => self.object_at(at, heading),
            // The file the link is in, whether or not this index holds it.
            Go::Own(heading) => match from {
                Some(file) => Destination::Object {
                    id: file.id(),
                    path: file.path().to_owned(),
                    heading,
                },
                None => Destination::Nothing {
                    words: target.to_owned(),
                },
            },
            Go::Many(positions, heading) => self.several(&positions, target, heading),
            Go::Timeline(id) => Destination::Timeline(id),
            Go::Missing(_) | Go::Reload(_) | Go::Join(_) => Destination::Nothing {
                words: target.to_owned(),
            },
        }
    }

    /// A bold name in prose: the one item whose name is the words, in any case (a `#` is part of
    /// the name: **Room #3** is the note `Room #3`).
    pub fn bold_name(&self, words: &str) -> Destination {
        match self.by_lower.get(&words.to_lowercase()).map(Vec::as_slice) {
            Some(&[at]) => self.object_at(at, None),
            Some(positions) if positions.len() > 1 => self.several(positions, words, None),
            _ => Destination::Nothing {
                words: words.to_owned(),
            },
        }
    }

    /// The item a destination's object is: the file `path` of the id, or the item the id
    /// names when that is the file (a heading's item has no file of its own).
    pub fn place(&self, id: Uuid, path: &str) -> Option<usize> {
        let at = self.position(id)?;
        if self.items[at].entry.path == path {
            return Some(at);
        }
        self.files_with_id(id)
            .iter()
            .copied()
            .find(|&at| self.items[at].entry.path == path)
    }

    /// A link to the item `id` (a World reader's link, a plan's encounter): its file, when this
    /// index holds it.
    pub fn destination_of(&self, id: Uuid) -> Option<Destination> {
        Some(self.object_at(self.position(id)?, None))
    }

    /// A Lookup result's destination: its item, or for a heading's result its note at the
    /// heading, as choosing the result opens it.
    pub fn result_destination(&self, position: usize) -> Destination {
        let (at, heading) = self.target_of(position);
        self.object_at(at, heading)
    }

    /// A row's link to the entry `id` in the file `path`: that file's item, when it is still the
    /// same file.
    pub fn entry_link(&self, id: Uuid, path: &str) -> Destination {
        match self.place(id, path) {
            Some(at) => self.object_at(at, None),
            _ => Destination::Nothing {
                words: path.to_owned(),
            },
        }
    }

    /// The card of a link to `to`: the object's facts, from the index. `None` for a link the
    /// card has nothing to say about (a Timeline event's link, an object this index does not
    /// hold: a Library entry of a package the campaign does not see).
    pub fn card(&self, to: &Destination) -> Option<Card> {
        match to {
            Destination::Object { id, path, .. } => {
                let at = self.place(*id, path)?;
                Some(Card::Object(self.facts_of(&self.items[at])))
            }
            Destination::Several { .. } => Some(Card::Many),
            Destination::Nothing { .. } => Some(Card::Missing),
            Destination::Timeline(_) | Destination::Pending(_) => None,
        }
    }

    fn facts_of(&self, item: &Item) -> Facts {
        let mut facts = item
            .card
            .get_or_init(|| Box::new(Facts::of(item)))
            .as_ref()
            .clone();
        // Names can change with the surrounding index, independently of the note.
        facts.name = self.name_of(item).to_owned();
        facts
    }
}

impl Facts {
    pub fn for_spell(name: String, display: crate::library::reader::SpellDisplay) -> Self {
        Self {
            name,
            kind: "Spell".into(),
            spell: Some(display),
            ..Self::default()
        }
    }

    pub fn facts(&self) -> &[(String, String)] {
        self.spell
            .as_ref()
            .map_or(&self.facts, |spell| &spell.facts)
    }

    fn of(item: &Item) -> Self {
        let entry = &item.entry;
        let creature = entry.fields.get("splat_creature");
        if let Some(spell) = entry.spell() {
            let words = crate::note_editor::comments::without_comments(spell.description);
            return Self {
                line: shorten(words.trim().lines().next().unwrap_or_default()),
                ..Self::for_spell(
                    String::new(),
                    crate::library::reader::SpellDisplay::new(&spell, item.is_builtin()),
                )
            };
        }
        let magic = entry.fields.get("splat_item");
        let (kind, facts) = if let Some(creature) = creature.filter(|_| entry.kind == "creature") {
            ("Creature".to_owned(), creature_facts(entry, creature))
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
            kind,
            facts,
            line: first_line(item),
            ..Self::default()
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

/// Kind and rarity.
fn item_facts(item: &Value) -> Vec<(String, String)> {
    let kind = shown(item.get("weapon_category")).or_else(|| shown(item.get("category")));
    [("Kind", kind), ("Rarity", shown(item.get("rarity")))]
        .into_iter()
        .filter_map(|(label, value)| Some((label.to_owned(), presentation::book_case(&value?))))
        .collect()
}

/// A card's first line: a World note's first paragraph, else the first line of prose in the
/// note's words (no heading, table, quote, list mark, image or comment), at most `FIRST_LINE`
/// characters.
fn first_line(item: &Item) -> String {
    let summary = item.summary();
    let line = if summary.is_empty() {
        item.entry
            .body
            .lines()
            .map(|line| line.trim().trim_end_matches('\\').trim())
            .find(|line| {
                !line.is_empty()
                    && !line.starts_with(['#', '|', '>', '!', '<', '-', '*', '%', '`'])
                    && !presentation::hidden_provenance_line(line)
            })
            .unwrap_or_default()
    } else {
        summary.lines().next().unwrap_or_default()
    };
    shorten(line)
}

fn shorten(line: &str) -> String {
    match line.char_indices().nth(FIRST_LINE) {
        Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
        None => line.to_owned(),
    }
}
