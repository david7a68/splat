//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::{Place, Span};
use serde_json::{Map, Value};

/// A kind of tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The party, one item for each player.
    Party,
    /// The open fight: its round, whose turn it is and its sides.
    Run,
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
            _ => Self::Unknown(Unknown { fields, text: None }),
        }
    }

    /// Its `kind` and that kind's settings, as the file holds them.
    pub fn fields(&self) -> Map<String, Value> {
        let word = |word: &str| Map::from_iter([("kind".to_owned(), Value::from(word))]);
        match self {
            Self::Party => word("party"),
            Self::Run => word("run"),
            Self::Unknown(unknown) => unknown.fields.clone(),
        }
    }
}
