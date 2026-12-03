//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::Span;
use serde_json::{Map, Value};

/// A kind of tile.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The party, one item for each player.
    Party,
    /// The open fight: its round, whose turn it is and its sides.
    Run,
    /// The quick actions chosen in its settings, as buttons.
    QuickActions(QuickActions),
    /// The Due list of the trackers.
    Due,
    /// A kind this Splat does not know or has not built yet.
    Unknown(Unknown),
}

/// A tile of a kind this Splat cannot show: the whole tile as the file holds it, every field
/// with its value. Only a repair of its id or its place, or a move, may change it
/// (`file::write`).
#[derive(Clone, Debug, PartialEq)]
pub struct Unknown {
    raw: Map<String, Value>,
}

impl Unknown {
    /// Its `kind`, as the file names it.
    pub fn word(&self) -> Option<&str> {
        self.raw.get("kind").and_then(Value::as_str)
    }

    /// The whole tile as the file holds it.
    pub fn raw(&self) -> &Map<String, Value> {
        &self.raw
    }
}

/// A quick-action tile's settings: the quick actions chosen, in the order the DM ticked them,
/// each by its reference (`trackers::ActionRef`). The file keeps a reference whose action is no
/// longer in play; the tile shows it as missing.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QuickActions {
    #[serde(default)]
    pub actions: Vec<crate::trackers::ActionRef>,
}

impl QuickActions {
    /// What the chosen action `reference` names among the quick actions in play
    /// (`trackers::view::quick_actions`): those of its tracker and line with its label, and of
    /// them the `nth` when it has one. A label that names two actions without `nth` names both
    /// (`Many`), and the tile presses neither: it never guesses.
    pub fn resolve<'a>(
        reference: &crate::trackers::ActionRef,
        in_play: &'a [crate::trackers::view::QuickAction],
    ) -> super::resolved::Resolved<&'a crate::trackers::view::QuickAction> {
        use super::resolved::Resolved;
        let mut named = in_play.iter().filter(|action| {
            action.reference.tracker == reference.tracker
                && action.reference.line == reference.line
                && action.reference.label == reference.label
        });
        match reference.nth {
            Some(nth) => match nth.checked_sub(1).and_then(|skip| named.nth(skip as usize)) {
                Some(action) => Resolved::One(action),
                None => Resolved::None,
            },
            None => Resolved::from_matches(named),
        }
    }
}

/// A kind's title, least span (below which a resize stops) and default span (for a new tile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub title: &'static str,
    pub least: Span,
    pub default: Span,
}

/// A quick-action tile's `kind` in the file.
const QUICK_ACTIONS: &str = "quick-actions";

const fn span(cols: u16, rows: u32) -> Span {
    Span { cols, rows }
}

impl Kind {
    /// Its title, least span and default span (`docs/design-system.md`, The tile).
    pub fn spec(&self) -> Spec {
        match self {
            Self::Party => Spec {
                title: "Party",
                least: span(2, 2),
                default: span(4, 3),
            },
            Self::Run => Spec {
                title: "Fight",
                least: span(2, 1),
                default: span(3, 2),
            },
            Self::QuickActions(_) => Spec {
                title: "Quick actions",
                least: span(2, 1),
                default: span(3, 2),
            },
            Self::Due => Spec {
                title: "Due",
                least: span(2, 2),
                default: span(3, 3),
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

    /// The line a tile shows under its title in Arrange mode, in place of its content: what
    /// its settings say, in one line (a section tile: `This session · NPCs`), from the tile's
    /// data (the kind's own view is not built in Arrange). `None` when the title says it all
    /// (`Party`): its stand-in is its title line only. It never repeats the title.
    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Party | Self::Run | Self::Due => None,
            Self::QuickActions(quick) => Some(match quick.actions.len() {
                0 => "None chosen".to_owned(),
                1 => "1 action chosen".to_owned(),
                n => format!("{n} actions chosen"),
            }),
            Self::Unknown(_) => Some("Needs a newer Splat".to_owned()),
        }
    }

    /// The kind a tile names (`"kind": "party"`), from the whole tile as the file holds it,
    /// with the tile's fields that this Splat does not know (a newer Splat's), which the tile
    /// keeps (`Tile::extra`). A kind it does not know keeps the whole tile ([`Kind::Unknown`]).
    /// A kind with settings takes its own fields out of what it leaves.
    pub fn read(mut tile: Map<String, Value>) -> (Self, Map<String, Value>) {
        let known = match tile.get("kind").and_then(Value::as_str) {
            Some("party") => Self::Party,
            Some("run") => Self::Run,
            Some("due") => Self::Due,
            // Settings that do not read keep the whole tile, as a newer Splat's would be kept.
            Some(QUICK_ACTIONS) => match tile
                .get("actions")
                .map(|actions| serde_json::from_value(actions.clone()))
                .transpose()
            {
                Ok(actions) => Self::QuickActions(QuickActions {
                    actions: actions.unwrap_or_default(),
                }),
                Err(_) => return (Self::Unknown(Unknown { raw: tile }), Map::new()),
            },
            _ => return (Self::Unknown(Unknown { raw: tile }), Map::new()),
        };
        for field in ["id", "col", "row", "cols", "rows", "kind"] {
            tile.remove(field);
        }
        // A kind's own settings leave what it keeps as unknown.
        if let Self::QuickActions(_) = known {
            tile.remove("actions");
        }
        (known, tile)
    }

    /// Its `kind` and that kind's settings, as the file holds them (a kind this Splat does not
    /// know: the whole tile).
    pub fn fields(&self) -> Map<String, Value> {
        let word = |word: &str| Map::from_iter([("kind".to_owned(), Value::from(word))]);
        match self {
            Self::Party => word("party"),
            Self::Run => word("run"),
            Self::Due => word("due"),
            Self::QuickActions(quick) => {
                let mut fields = word(QUICK_ACTIONS);
                fields.insert(
                    "actions".to_owned(),
                    serde_json::to_value(&quick.actions).expect("references are plain data"),
                );
                fields
            }
            Self::Unknown(unknown) => unknown.raw.clone(),
        }
    }
}
