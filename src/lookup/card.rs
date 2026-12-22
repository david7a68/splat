//! Where a link goes, and what its card says (`kit::link_card`).
//! A link's host finds its [`Destination`] once, by the rule its press follows: a note link by
use super::{ContentIndex, Item};
use crate::library::presentation;
use crate::world::Go;
use serde_yaml_ng::Value;
use uuid::Uuid;

pub const LINK_MANY: &str = "This link matches more than one note.";
pub const LINK_MISSING: &str = "Not found in this campaign.";

const FIRST_LINE: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Pending(PendingLink),
    Object {
        id: Uuid,
        path: String,
        heading: Option<String>,
    },
    Several {
        files: Vec<super::NoteFile>,
        words: String,
        heading: Option<String>,
    },
    Nothing {
        words: String,
    },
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

    pub fn object(&self) -> Option<Uuid> {
        match self {
            Self::Object { id, .. } => Some(*id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    Object(Facts),
    Many,
    Missing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub kind: String,
    facts: Vec<(String, String)>,
    pub line: String,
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

    pub fn note_link(&self, target: &str, from: Option<&super::NoteFile>) -> Destination {
        match self.resolve_link(target, from) {
            Go::Item(at, heading) => self.object_at(at, heading),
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

    pub fn bold_name(&self, words: &str) -> Destination {
        match self
            .tables
            .by_lower
            .get(&words.to_lowercase())
            .map(Vec::as_slice)
        {
            Some(&[at]) => self.object_at(at, None),
            Some(positions) if positions.len() > 1 => self.several(positions, words, None),
            _ => Destination::Nothing {
                words: words.to_owned(),
            },
        }
    }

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

    pub fn destination_of(&self, id: Uuid) -> Option<Destination> {
        Some(self.object_at(self.position(id)?, None))
    }

    pub fn result_destination(&self, position: usize) -> Destination {
        let (at, heading) = self.target_of(position);
        self.object_at(at, heading)
    }

    pub fn entry_link(&self, id: Uuid, path: &str) -> Destination {
        match self.place(id, path) {
            Some(at) => self.object_at(at, None),
            _ => Destination::Nothing {
                words: path.to_owned(),
            },
        }
    }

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

fn shown(value: Option<&Value>) -> Option<String> {
    let value = value.filter(|value| !crate::library::reader::blank(value))?;
    Some(crate::library::reader::display_value(value))
}

fn stat(entry: &splat::content::Entry, name: &str) -> Option<String> {
    let stat = entry.fields.get("splat_stats")?.get(name)?;
    let value = shown(stat.get("value"))?;
    Some(match shown(stat.get("unit")) {
        Some(unit) => format!("{value} {unit}"),
        None => value,
    })
}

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

fn item_facts(item: &Value) -> Vec<(String, String)> {
    let kind = shown(item.get("weapon_category")).or_else(|| shown(item.get("category")));
    [("Kind", kind), ("Rarity", shown(item.get("rarity")))]
        .into_iter()
        .filter_map(|(label, value)| Some((label.to_owned(), presentation::book_case(&value?))))
        .collect()
}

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
