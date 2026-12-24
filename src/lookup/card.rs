//! Where a link goes, and what its card says (`kit::link_card`).
//! A link's host finds its [`Destination`] once, by the rule that its press follows.
use super::{ContentIndex, Item, RelativeLink};
use crate::library::presentation;
use crate::world::Go;
use crate::world::lines::{Kind, Line, lines, visible};
use serde_yaml_ng::Value;
use splat::content::links::LinkText;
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
    Canvas(String),
}

/// A link that waits for the index. A `relative` one is a path, not a note's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingLink {
    pub target: String,
    pub relative: bool,
    pub from: Option<super::NoteFile>,
}

impl PendingLink {
    pub(crate) fn resolve(&self, index: &ContentIndex) -> Destination {
        let (words, from) = (self.target.clone(), self.from.as_ref());
        if !self.relative {
            return index.note_link(&words, from);
        }
        match index.relative_link(&words, from) {
            Some(RelativeLink::Note(at, section)) => {
                let heading = LinkText::of(&section).heading;
                index.object_at(at, heading.map(super::last_heading))
            }
            Some(RelativeLink::Canvas(name)) => Destination::Canvas(name),
            Some(RelativeLink::Name(name, section)) => {
                index.note_link(&format!("{name}{section}"), from)
            }
            Some(RelativeLink::Missing(path, section)) => Destination::Nothing {
                words: format!("{path}{section}"),
            },
            None => Destination::Nothing { words },
        }
    }
}

impl Destination {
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
            None => Self::Pending(PendingLink {
                target: target.to_owned(),
                relative: false,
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
    /// The picture of a World note.
    pub picture: Option<std::path::PathBuf>,
    pub spell: Option<crate::library::reader::SpellDisplay>,
}

impl ContentIndex {
    pub fn object_at(&self, at: usize, heading: Option<String>) -> Destination {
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
            Go::Canvas(name) => Destination::Canvas(name),
            Go::Missing(_) => Destination::Nothing {
                words: target.to_owned(),
            },
        }
    }

    pub fn bold_name(&self, words: &str) -> Destination {
        match self.titled(&words.to_lowercase()).collect::<Vec<_>>()[..] {
            [] => Destination::Nothing {
                words: words.to_owned(),
            },
            [at] => self.object_at(at, None),
            ref found => self.several(found, words, None),
        }
    }

    /// The rule of an action, such as `Dash [Action]`.
    pub fn action_rule(&self, name: &str) -> Option<usize> {
        let name = format!("{} [action]", name.to_lowercase());
        let mut found = self.titled(&name).peekable();
        let first = found.peek().copied();
        found
            .find(|&at| self.items[at].entry.kind == "rule")
            .or(first)
    }

    /// The words of a short rule, for a page that shows them in place.
    pub fn rule_text(&self, at: usize) -> String {
        let entry = &self.items[at].entry;
        let body = crate::body_search::visible_body(entry);
        let sections = presentation::entry_sections(Some(entry), &body, &entry.name);
        let text = sections.iter().find(|part| part.title == "Source text");
        let text = text.or(sections.first()).map(|part| part.body);
        presentation::overview_markdown(text.unwrap_or_default())
    }

    pub fn destination_of(&self, id: Uuid) -> Option<Destination> {
        Some(self.object_at(self.position(id)?, None))
    }

    pub fn entry_link(&self, id: Uuid, path: &str) -> Destination {
        match self.at_file(id, path) {
            Some(at) => self.object_at(at, None),
            _ => Destination::Nothing {
                words: path.to_owned(),
            },
        }
    }

    pub fn card(&self, to: &Destination) -> Option<Card> {
        match to {
            Destination::Object { id, path, .. } => {
                let at = self.at_file(*id, path)?;
                let item = &self.items[at];
                let mut facts = Facts::of(item);
                facts.name = self.name_of(item).to_owned();
                facts.picture = self.picture(item).map(|(_, path)| path.to_path_buf());
                Some(Card::Object(facts))
            }
            Destination::Several { .. } => Some(Card::Many),
            Destination::Nothing { .. } => Some(Card::Missing),
            Destination::Timeline(_) | Destination::Canvas(_) | Destination::Pending(_) => None,
        }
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

    /// A rule whose text the card gets apart.
    pub fn for_rule(name: String) -> Self {
        Self {
            name,
            kind: "Condition".into(),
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
            return Self {
                line: spell_line(spell.description),
                ..Self::for_spell(
                    String::new(),
                    crate::library::reader::SpellDisplay::new(&spell, item.is_builtin()),
                )
            };
        }
        let (kind, facts) = if let Some(creature) = creature.filter(|_| entry.kind == "creature") {
            ("Creature".to_owned(), creature_facts(entry, creature))
        } else if let Some(item) = crate::library::reader::item_summary(entry) {
            let kind = Some(item.identity).filter(|words| !words.is_empty());
            (kind.unwrap_or_else(|| "Item".to_owned()), item.facts)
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
            line: shorten(&first_words(item)),
            ..Self::default()
        }
    }
}

fn shown(value: Option<&Value>) -> Option<String> {
    crate::library::reader::shown(value?)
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

/// The second line of a result that has no match in its text: an item's or a creature's facts, else
/// the first line of the words. A sheet's own HP is not in its note, so a sheet gives its words.
pub(super) fn result_line(item: &Item) -> String {
    let entry = &item.entry;
    if let Some(spell) = entry.spell() {
        return spell_line(spell.description);
    }
    let creature = entry.fields.get("splat_creature");
    let creature = creature.filter(|_| entry.fields.get("splat_external").is_none());
    let mut words = Vec::new();
    let facts = if let Some(item) = crate::library::reader::item_summary(entry) {
        words.push(item.identity);
        item.facts
    } else if let Some(creature) = creature.filter(|_| entry.kind == "creature") {
        creature_facts(entry, creature)
    } else {
        Vec::new()
    };
    let facts = facts.into_iter().filter(|(label, _)| label != "CR");
    words.extend(facts.map(|(label, value)| format!("{label} {value}")));
    words.retain(|words| !words.is_empty());
    match words.is_empty() {
        true => shorten(&first_words(item)),
        false => words.join(" · "),
    }
}

/// The first words in the section of the heading with this number. The outline gives the text
/// between its headings, so no heading can be part of the words. A heading in a quote or an item
/// is not in the outline and has no section.
pub(super) fn line_under(item: &Item, heading: usize) -> Option<String> {
    let body = crate::world::edit::editor_body(&item.entry.body, &item.entry.name);
    let outline = crate::note_draft::headings::headings(body);
    outline.as_slice().get(heading)?;
    let shown = visible(body);
    let all = &outline.as_slice()[heading..];
    let end = outline.section_end(heading);
    let inside = all.iter().take_while(|own| own.lines.start < end);
    inside.enumerate().find_map(|(at, own)| {
        let next = all.get(at + 1).map_or(body.len(), |next| next.lines.start);
        let words = lines(&shown[own.lines.end..next], "", &Default::default());
        let words = words.iter().filter(|line| line.kind != Kind::Heading);
        let first = words.map(Line::words).find(|words| {
            // A picture leaves its label, which is `image` when the DM wrote none.
            let label = words.trim_matches(|c: char| !c.is_alphanumeric());
            !matches!(label, "" | "image")
        })?;
        Some(shorten(&first))
    })
}

/// The first words of a session note or an event that the line of its facts does not say.
pub(super) fn written_line(note: &super::Written) -> String {
    let lines = lines(&note.text, &note.title, &Default::default());
    let mut lines = lines.iter().filter(|line| line.kind != Kind::Heading);
    lines
        .find(|line| !note.says(&line.words()))
        .map(|line| shorten(&line.words()))
        .unwrap_or_default()
}

fn spell_line(description: &str) -> String {
    let words = crate::note_editor::comments::without_comments(description);
    shorten(words.trim().lines().next().unwrap_or_default())
}

/// The first words of an entry that a reader sees.
pub fn first_words(item: &Item) -> String {
    let summary = item.summary();
    if !summary.is_empty() {
        return summary.lines().next().unwrap_or_default().to_owned();
    }
    let body = crate::body_search::visible_body(&item.entry);
    // The tables of a book keep their data in comments and code.
    let body = splat::content::written::shown(&body);
    let code = splat::content::written::Fenced::of(&body);
    let mut end = 0;
    let lines = body.split_inclusive('\n').filter(|line| {
        end += line.len();
        !code.holds(end - line.trim_start().len())
    });
    let mut lines = lines.map(|line| line.trim().trim_end_matches('\\').trim());
    let words = lines.find(|line| {
        !line.is_empty()
            && !line.starts_with(['#', '|', '>', '!', '<', '-', '*', '%', '`', '^'])
            && !presentation::hidden_provenance_line(line)
    });
    words.unwrap_or_default().to_owned()
}

fn shorten(line: &str) -> String {
    match line.char_indices().nth(FIRST_LINE) {
        Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
        None => line.to_owned(),
    }
}
