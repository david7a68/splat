//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::{Pins, Place, Span};
use serde_json::{Map, Value};

/// A kind of tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The party, one item for each player.
    Party,
    /// The open fight: its round, whose turn it is and its sides.
    Run,
    /// The window's one Lookup, drawn in the grid in place of the side panel. A grid holds at
    /// most one ([`super::Grid::apply`]).
    Lookup,
    /// Pinned entries, kept as tabs in their order.
    Entries(Pins),
    /// A kind this Splat does not know or has not built yet.
    Unknown(Unknown),
}

/// A tile this Splat cannot show: its fields as the file holds them (its `kind` and that kind's
/// settings), kept whole, why it cannot show it, and the tile's JSON text as read, written back
/// as it was while the tile keeps the id and place it was read with.
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown {
    fields: Map<String, Value>,
    why: CannotShow,
    /// The tile's whole JSON text and the place it was read at.
    text: Option<(String, Place)>,
}

/// Why a tile cannot show, which its place says.
#[derive(Clone, Debug, PartialEq)]
pub enum CannotShow {
    /// A kind this Splat does not know or has not built yet.
    Newer,
    /// A second Lookup tile on one grid: a grid shows one.
    SecondLookup,
    /// Its settings cannot be read: the reader's words.
    Unreadable(String),
}

impl Unknown {
    /// What its place says.
    pub fn words(&self) -> String {
        match &self.why {
            CannotShow::Newer => "This tile needs a newer Splat.".to_owned(),
            CannotShow::SecondLookup => {
                "This grid has another Lookup tile. A grid shows one.".to_owned()
            }
            CannotShow::Unreadable(reason) => {
                format!("Splat cannot read this tile in DM screen.json: {reason}")
            }
        }
    }

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "tests read why a tile cannot show")
    )]
    pub fn why(&self) -> &CannotShow {
        &self.why
    }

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
            Self::Entries(_) => Spec {
                title: "Entries",
                least: span(3, 3),
                default: span(4, 6),
            },
            Self::Lookup => Spec {
                title: "Lookup",
                least: span(4, 4),
                default: span(4, 8),
            },
            // It may have any place: it shows one line.
            Self::Unknown(_) => Spec {
                title: "Tile",
                least: span(1, 1),
                default: span(1, 1),
            },
        }
    }

    /// The tile's title: the kind's, or, for a kind this Splat does not know, its word in the
    /// file with a capital (`Section`).
    pub fn title(&self) -> String {
        match self {
            Self::Unknown(unknown) => unknown
                .word()
                .map(crate::design::reader::human_label)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| self.spec().title.to_owned()),
            _ => self.spec().title.to_owned(),
        }
    }

    /// The kind a tile's fields name (`"kind": "party"`), with its settings; any other is kept
    /// whole as [`Kind::Unknown`].
    pub fn read(fields: Map<String, Value>) -> Self {
        match fields.get("kind").and_then(Value::as_str) {
            Some("party") => Self::Party,
            Some("run") => Self::Run,
            Some("lookup") => Self::Lookup,
            Some("entries") => match Pins::read(fields.get("pins")) {
                Ok(pins) => Self::Entries(pins),
                Err(reason) => Self::kept(fields, CannotShow::Unreadable(sentence(&reason))),
            },
            _ => Self::kept(fields, CannotShow::Newer),
        }
    }

    /// Its `kind` and that kind's settings, as the file holds them.
    pub fn fields(&self) -> Map<String, Value> {
        let word = |word: &str| Map::from_iter([("kind".to_owned(), Value::from(word))]);
        match self {
            Self::Party => word("party"),
            Self::Run => word("run"),
            Self::Lookup => word("lookup"),
            Self::Entries(pins) => {
                let mut fields = word("entries");
                fields.insert("pins".to_owned(), pins.to_value());
                fields
            }
            Self::Unknown(unknown) => unknown.fields.clone(),
        }
    }

    /// A tile Splat cannot show (a kind it does not know, a second Lookup tile, settings that do
    /// not read): its fields kept whole, so a write keeps it as the file had it.
    pub(super) fn kept(fields: Map<String, Value>, why: CannotShow) -> Self {
        Self::Unknown(Unknown {
            fields,
            why,
            text: None,
        })
    }

    /// Whether it is the Lookup tile, of which a grid holds at most one.
    pub fn is_lookup(&self) -> bool {
        matches!(self, Self::Lookup)
    }
}

/// A reader's words as a sentence: a capital and an end mark.
fn sentence(words: &str) -> String {
    let mut letters = words.trim().chars();
    let mut sentence: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    if !sentence.ends_with(['.', '?', '!']) {
        sentence.push('.');
    }
    sentence
}
