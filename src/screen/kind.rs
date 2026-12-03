//! What a tile shows: its kind, with that kind's settings. A new kind is one variant of
//! [`Kind`], its row in [`Kind::spec`] and its word in the file ([`Kind::read`]), and one module
//! for its view (`gui::pages::screen::tiles`). Until a kind is built, a tile of it is
//! [`Kind::Unknown`]: its JSON is kept as it was, and it shows `This tile needs a newer Splat.`
use super::Span;

/// A tile's title, by whose words it is: the tile draws a kind's name in the title's capitals
/// and the DM's words as they wrote them (`NPCs`, never `NPCS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Title {
    /// The kind's own name (`Party`), or a newer kind's word in the file.
    Kind(String),
    /// The DM's words: a section tile's heading.
    Words(String),
}

impl Title {
    /// Its words, as written.
    pub fn words(&self) -> &str {
        match self {
            Self::Kind(words) | Self::Words(words) => words,
        }
    }
}

impl std::fmt::Display for Title {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}
use serde::{Deserialize, Serialize};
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
    /// The words under one heading of a note (`Section`).
    Section(Section),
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

impl SectionFields {
    /// Its fields' names in the file: the tile keeps the others (`Tile::extra`).
    const NAMES: &[&str] = &["note", "heading"];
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

    /// The one muted line that stands for the tile where its view is not built (Arrange mode):
    /// `This session · NPCs`, or `Gate Mechanics · Forced trips`: the note, then the heading.
    pub fn summary(&self) -> String {
        let heading = self.heading.trim();
        match &self.target {
            Target::ThisSession => format!("This session · {heading}"),
            Target::Note(path) => {
                let note = std::path::Path::new(path)
                    .file_stem()
                    .map_or_else(|| path.clone(), |stem| stem.to_string_lossy().into_owned());
                format!("{note} · {heading}")
            }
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

    /// The tile's title: the DM's words for a section tile (its heading), else the kind's name
    /// (for a kind this Splat does not know, its word in the file with a capital: `Entries`).
    pub fn title(&self) -> Title {
        match self {
            Self::Section(section) if !section.heading.trim().is_empty() => {
                Title::Words(section.heading.trim().to_owned())
            }
            Self::Unknown(unknown) => Title::Kind(
                unknown
                    .word()
                    .map(crate::design::reader::human_label)
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| self.spec().title.to_owned()),
            ),
            Self::Section(_) | Self::Party | Self::Run | Self::QuickActions(_) | Self::Due => {
                Title::Kind(self.spec().title.to_owned())
            }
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
            Self::Section(section) => Some(section.summary()),
            Self::Unknown(_) => Some("Needs a newer Splat".to_owned()),
        }
    }

    /// The kind a tile names (`"kind": "party"`), from the whole tile as the file holds it,
    /// with the tile's fields that this Splat does not know (a newer Splat's), which the tile
    /// keeps (`Tile::extra`). A kind it does not know keeps the whole tile ([`Kind::Unknown`]).
    /// A kind with settings takes its own fields out of what it leaves; a known kind whose
    /// settings do not read (a heading that is not words) keeps the whole tile too.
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
            Some("section") => {
                match serde_json::from_value::<Section>(Value::Object(tile.clone())) {
                    Ok(section) => {
                        for field in SectionFields::NAMES {
                            tile.remove(*field);
                        }
                        Self::Section(section)
                    }
                    Err(_) => return (Self::Unknown(Unknown { raw: tile }), Map::new()),
                }
            }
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
            Self::Section(section) => section.fields(),
            Self::Unknown(unknown) => unknown.raw.clone(),
        }
    }
}
