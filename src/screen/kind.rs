//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::{Place, Span};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A kind of tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The party, one item for each player.
    Party,
    /// The open fight: its round, whose turn it is and its sides.
    Run,
    /// The words under one heading of a note (`Section`).
    Section(Section),
    /// A kind this Splat does not know or has not built yet.
    Unknown(Unknown),
}

/// A tile of a kind this Splat cannot show: its fields as the file holds them (its `kind` and
/// that kind's settings), kept whole, and the tile's JSON text as read, written back as it was
/// while the tile keeps the id and place it was read with.
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown {
    fields: Map<String, Value>,
    /// The tile's whole JSON text and the place it was read at.
    text: Option<(String, Place)>,
}

impl Unknown {
    /// Its `kind`, as the file names it.
    pub fn word(&self) -> Option<&str> {
        self.fields.get("kind").and_then(Value::as_str)
    }

    /// Its fields as the file holds them.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the tests of the model read them")
    )]
    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    /// Keep the tile's JSON text, read at `place` with its own id.
    pub(super) fn keep_text(&mut self, text: String, place: Place) {
        self.text = Some((text, place));
    }

    /// The tile's JSON text as read, while it is still at `place`.
    pub(super) fn text_at(&self, place: Place) -> Option<&str> {
        self.text
            .as_ref()
            .filter(|(_, read)| *read == place)
            .map(|(text, _)| text.as_str())
    }
}

/// The note a section tile reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The note of the session being played: the tile follows to the next session.
    ThisSession,
    /// One note of the campaign, by its path from the campaign's root.
    Note(String),
}

/// A section tile's settings: the note and the heading whose words it shows. In the file, a
/// tile's `heading` and, for a note of the campaign, its `note` (a path from the campaign's
/// root); with no `note`, the tile is on this session's note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SectionFields", into = "SectionFields")]
pub struct Section {
    pub target: Target,
    /// The heading's words, found without regard to case (`sessions::section`).
    pub heading: String,
}

/// A section tile's settings as the file holds them.
#[derive(Serialize, Deserialize)]
struct SectionFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    heading: String,
}

impl From<SectionFields> for Section {
    fn from(fields: SectionFields) -> Self {
        Self {
            target: fields.note.map_or(Target::ThisSession, Target::Note),
            heading: fields.heading,
        }
    }
}

impl From<Section> for SectionFields {
    fn from(section: Section) -> Self {
        Self {
            note: match section.target {
                Target::ThisSession => None,
                Target::Note(path) => Some(path),
            },
            heading: section.heading,
        }
    }
}

impl Section {
    /// A tile on this session's heading `heading`.
    pub fn this_session(heading: impl Into<String>) -> Self {
        Self {
            target: Target::ThisSession,
            heading: heading.into(),
        }
    }

    /// Its fields in the file, beside its `kind` (the write keeps them).
    pub fn fields(&self) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("kind".to_owned(), Value::from("section"));
        if let Ok(Value::Object(settings)) = serde_json::to_value(self) {
            fields.extend(settings);
        }
        fields
    }
}

/// A kind's title, least span (below which a resize stops) and default span (for a new tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub title: &'static str,
    pub least: Span,
    pub default: Span,
}

const fn span(cols: u16, rows: u32) -> Span {
    Span { cols, rows }
}

impl Kind {
    /// Its title, least span and default span (`docs/design-system.md`, The tile).
    pub fn spec(&self) -> Spec {
        match self {
            Self::Party => Spec {
                title: "Party",
                least: span(2, 1),
                default: span(4, 3),
            },
            Self::Run => Spec {
                title: "Fight",
                least: span(2, 1),
                default: span(3, 2),
            },
            Self::Section(_) => Spec {
                title: "Section",
                least: span(3, 2),
                default: span(4, 5),
            },
            // It may have any place: it shows one line.
            Self::Unknown(_) => Spec {
                title: "Tile",
                least: span(1, 1),
                default: span(1, 1),
            },
        }
    }

    /// The tile's title: the kind's; a section tile's heading words; or, for a kind this Splat
    /// does not know, its word in the file with a capital (`Entries`).
    pub fn title(&self) -> String {
        match self {
            Self::Section(section) if !section.heading.trim().is_empty() => {
                section.heading.trim().to_owned()
            }
            Self::Unknown(unknown) => unknown
                .word()
                .map(crate::design::reader::human_label)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| self.spec().title.to_owned()),
            _ => self.spec().title.to_owned(),
        }
    }

    /// The kind a tile's fields name (`"kind": "party"`), with its settings; any other, and a
    /// known kind whose settings do not read (a heading that is not words), is kept whole as
    /// [`Kind::Unknown`].
    pub fn read(fields: Map<String, Value>) -> Self {
        match fields.get("kind").and_then(Value::as_str) {
            Some("party") => Self::Party,
            Some("run") => Self::Run,
            Some("section") => {
                match serde_json::from_value::<Section>(Value::Object(fields.clone())) {
                    Ok(section) => Self::Section(section),
                    Err(_) => Self::Unknown(Unknown { fields, text: None }),
                }
            }
            _ => Self::Unknown(Unknown { fields, text: None }),
        }
    }

    /// Its `kind` and that kind's settings, as the file holds them.
    pub fn fields(&self) -> Map<String, Value> {
        let word = |word: &str| Map::from_iter([("kind".to_owned(), Value::from(word))]);
        match self {
            Self::Party => word("party"),
            Self::Run => word("run"),
            Self::Section(section) => section.fields(),
            Self::Unknown(unknown) => unknown.fields.clone(),
        }
    }
}
